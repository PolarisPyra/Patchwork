# Development chat tools

The chat tools for plugins, previews, reviews, schedules, the session, terminals and upkeep. The
[tool reference](tool-reference.md) explains the counts and the markings.

### Plugins (5)

- `deep_research` Hand a question to a research chat that searches widely, compares
  sources and writes a cited report.

- `list_available_plugins_to_install` List MCP servers that can be added to Patchwork,
  and which are added already.

- `load_workspace_dependencies` List the workspace's dependencies from its package
  files, and install them when asked.

- `request_plugin_install` Add an MCP server, after the person agrees: one from
  list_available_plugins_to_install by name, or any by command or url.

- `suggest_plugin_install` Suggest an MCP server to the person with a button that adds
  it, without adding it yet.

### Preview (13)

- `preview_click` Click an element of a preview.

- `preview_console_logs` Read a preview's console messages and errors.

- `preview_eval` Run JavaScript in a preview and return its value.

- `preview_fill` Set a preview's form fields as typing would.

- `preview_inspect` Read an element's box, computed styles and markup.

- `preview_list` List the chat's previews.

- `preview_logs` Read what a preview's server printed.

- `preview_network` Read the requests a preview made.

- `preview_resize` Set a preview's size, as a phone (390 by 844), tablet or desktop.

- `preview_screenshot` Take a screenshot of a preview, shown to the person and returned
  to you.

- `preview_snapshot` List what is on a preview that a person can see and use, each with
  a reference.

- `preview_start` Start a dev server in the chat's folder and open it in the chat's
  browser. use this rather than starting servers in the shell.

- `preview_stop` Stop a preview's server.

### Review (5)

- `mcp_events` Read the state of the MCP servers: which are connected, which failed and
  why, and their tools.

- `monitor` Run a command and watch what it prints until a line matches, it ends, or
  time runs out.

- `report_findings` Report review findings to the person as a list they can open at each
  file and line, most severe first.

- `run_workflow` Run a workflow: start one chat for each step, each with its own prompt,
  side by side, and show them to the person.

- `suggest_skills` Suggest skills from this computer that fit the task, so the person
  can turn them on.

### Schedule (10)

- `create_scheduled_task` Schedule a prompt to run on its own at set times, each run in
  a new chat, on this chat's agent and model.

- `cron_create` Schedule a prompt with a five-field cron line, such as "30 9 * * 1-5".

- `delete_scheduled_task` **(also in dispatcher)** Delete a scheduled task.

- `list_scheduled_tasks` **(also in dispatcher)** List the scheduled tasks, with when
  each runs next.

- `list_task_runs` List a scheduled task's recent runs: when each started, whether it
  failed or was skipped, and the chat it ran in.

- `remote_trigger` Make a task that a POST to a local web address starts, for CI or
  another service to call.

- `run_scheduled_task` **(also in dispatcher)** Run a scheduled task now.

- `schedule_wakeup` Send this chat a message after a delay, to check back on something
  without the person asking.

- `suggest_automation` Suggest a scheduled task the person can create with one click,
  for work that recurs.

- `update_scheduled_task` Change a scheduled task. what is left out stays.

### Session (13)

- `discard_drafts` Discard this chat's drafts.

- `dismiss_task` Take back a task suggested with spawn_task.

- `handoff_thread` Hand the work on to a new chat in this project, with a summary of
  where it stands, when this chat's context is full or the work changes course.

- `mark_chapter` Start a new chapter of this conversation, shown as a heading in the
  transcript, when the work moves on to a new part.

- `send_to_draft` Keep text as a draft the person can put in the composer with one
  click, such as a follow-up prompt or a reply to send elsewhere.

- `set_auto_merge` Turn GitHub auto-merge on or off for a pull request, through gh.

- `set_session_effort` Set this chat's reasoning effort.

- `set_session_fast_mode` Turn fast mode on or off for this chat's Claude turns.

- `set_session_model` Switch this chat to another model, and optionally another agent,
  from the next turn on.

- `show_draft` Show a draft kept with send_to_draft, the newest when no id is given.

- `spawn_task` Suggest a task the person can start in its own chat with one click, for
  work outside this chat's scope that you noticed.

- `subagent_handback` From a sub agent, send its findings back to the chat that started
  it, as a message there.

- `try_drafts` Start each draft, or the ones named, as a prompt in a chat of its own in
  this project.

### Terminal (5)

- `list_terminal_tabs` List the terminals open in Patchwork: yours and the person's,
  with their folders and whether their shell still runs.

- `open_terminal_tab` Open a terminal of your own in the chat's folder, running the
  person's shell.

- `read_terminal` Read the last lines a terminal printed: one of yours, or one the
  person has open in Patchwork.

- `run_in_terminal` Type a command into one of your terminals and return what it printed
  once its output pauses.

- `stop_terminal_tab` Close one of your terminals, ending its shell and every process it
  started.

### Upkeep (2)

- `get_storage_usage` Show how much disk Patchwork's data takes: this chat's folder,
  every chat's, the task worktrees and the rest.

- `sync_with_base_branch` Bring the chat's branch up to date with its base branch: fetch
  it and merge it in, or rebase onto it.

