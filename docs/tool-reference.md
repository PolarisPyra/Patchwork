# Patchwork 26.12.64 tool reference

Patchwork registers 134 [chat tools](#chat-tools) and 64 [dispatcher capabilities](#dispatcher-capabilities).
Nine are shared, giving 189 unique names. Shared tools appear once, under chat tools,
and are marked **also in dispatcher**.

Availability depends on the provider, permissions, project and configuration.
This reference excludes external MCP servers and provider-specific tools.

## Chat tools

### Artifacts (12)

- `create_artifact` Make an artifact the person can open, keep and save: a page (html),
  a document (markdown), a presentation (Markdown slides separated by lines of ---), a
  spreadsheet (comma separated values, first row the headers), a drawing (svg), data
  (json), code or text.

- `delete_artifact` Delete an artifact and its versions, after the person agrees.

- `duplicate_artifact` Copy an artifact under a new title.

- `get_artifact` Read an artifact's content, or an older version of it.

- `list_artifact_templates` List the templates create_artifact can start from.

- `list_artifacts` List the chat's artifacts.

- `rename_artifact` Give an artifact a new title.

- `render_artifact` Show an artifact to the person in the canvas.

- `run_artifact_code` Run JavaScript in an artifact as the browser draws it, to read or
  check what it shows, such as counting slides or rows or reading a computed value.

- `screenshot_artifact` Take a screenshot of a page, document or drawing artifact as the
  browser draws it.

- `update_artifact` Change an artifact: give content to replace it all, or old and new
  to replace one passage.

- `verify_artifact` Check an artifact works: pages load without console errors or failed
  requests, drawings and data parse.

### Browser (19)

- `browser_bookmarks` Search the person's browser bookmarks, from Chromium-family
  browsers on this computer.

- `browser_click` Click an element, or a point of the page.

- `browser_close` Close the chat's browser and its tabs.

- `browser_file_upload` Choose files for a file input on the page, as picking them in
  the file dialog would.

- `browser_find` Find the elements on the page whose text, label or address matches
  words.

- `browser_form_input` Set form fields as typing would: text fields, selects, checkboxes
  and radios.

- `browser_get_page_text` Read the page's text, as a person reading it would see it.

- `browser_gif_creator` Record the browser as a GIF: start, then act, then stop to save
  it.

- `browser_javascript` Run JavaScript in the page and return its value, awaited when it
  is a promise.

- `browser_navigate` Open a web address in the chat's own browser, or go back or
  forward, and wait for the page to load.

- `browser_press_key` Press a key such as Enter, Tab, Escape, ArrowDown or PageDown.

- `browser_read_console_messages` Read the page's console messages and uncaught errors.

- `browser_read_network_requests` Read the requests the page made, with their status.

- `browser_read_page` List what is on the page that a person can see and use, each with
  a reference such as e12 that the other browser tools take.

- `browser_resize` Set the page's size, to see it as on a phone or a wide screen.

- `browser_screenshot` Take a screenshot of the page, shown to the person and returned
  to you.

- `browser_scroll` Scroll the page, or to an element.

- `browser_tabs` List, open, switch to or close the browser's tabs.

- `browser_type` Type text into the focused element, or into target after clicking it,
  optionally pressing Enter after.

### Computer (7)

- `computer_actions` Do several steps on the person's screen at once, asked for
  together: move, click, double_click, right_click, mouse_down, mouse_up, drag (from x,
  y to to_x, to_y), type, key, hold_key (keys for ms), scroll, cursor_position and wait.

- `computer_click` Click on the person's screen, after they allow it.

- `computer_key` Press keys on the person's computer, such as Return, ctrl+s or alt+Tab.

- `computer_move` Move the pointer on the person's screen.

- `computer_screenshot` Take a screenshot of the person's screen, after they allow it.

- `computer_scroll` Scroll the person's screen.

- `computer_type` Type text into what has focus on the person's screen.

### Delivery (3)

- `push_notification` Show the person a desktop notification, for something they should
  see now even when Patchwork is in the background, such as a long build finishing.

- `send_message_to_user` Tell the person something while you keep working, without
  ending the turn: progress, a warning or a finding.

- `send_user_file` Hand the person a file you made or found, shown as a card they can
  open in the canvas or save elsewhere.

### Desktop (5)

- `list_apps` List the applications installed on the computer that can be opened,
  optionally only those whose name has some words.

- `open_application` Open an installed application, optionally with files.

- `read_clipboard` Read the text on the person's clipboard.

- `request_keep_awake` Keep the computer from sleeping while long work runs, for a
  number of minutes.

- `write_clipboard` Put text on the person's clipboard, ready to paste.

### History (3)

- `archive_chat` **(also in dispatcher)** Archive another chat, which stops its reply
  and takes it off the chat list, or bring an archived chat back.

- `get_usage` Show how much of this chat's agent's usage limits is used, and when each
  limit resets.

- `search_chats` Search what earlier chats said: their titles and every message, for the
  chats this chat can see.

### Media (4)

- `hatch_pet` Hatch the chat's pet: a small creature drawn from its name, the same each
  time for the same name.

- `image_gen` Make a picture from a description with OpenAI's image model, through the
  person's ChatGPT sign-in in Codex or else their OpenAI API key, after they agree.

- `latex` Typeset LaTeX and show it as a picture: an equation, or a whole document
  compiled to PDF.

- `visualize` Draw a chart, diagram or picture and show it to the person: a bar, line or
  pie chart from data, or SVG or HTML you write.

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

### Workspace (13)

- `bind_pr` Tie a pull request to this chat, so get_pr_status uses it when none is
  named.

- `export_transcript` Save this chat's conversation as a Markdown file and hand it to
  the person.

- `get_pr_status` Show a pull request's state: its checks, review decision, whether it
  can merge and whether auto-merge is on.

- `memory_append` Add a line to the end of a note, making it when there is none.

- `memory_delete` Delete a note that is no longer true.

- `memory_list` List the notes kept for this project and for every chat.

- `memory_read` Read a note kept with memory_write.

- `memory_str_replace` Replace text that appears once in a note.

- `memory_write` Keep a note for later chats, replacing one of the same name: how the
  project builds, the person's preferences, decisions and their reasons.

- `open_in_editor` Open a file in the person's own code editor, such as VS Code or Zed.

- `reveal_path` Show a file or folder in the person's file manager.

- `set_chat_title` Rename this chat in the person's chat list, when its first title no
  longer says what it is about.

- `unbind_pr` Untie the pull request bound with bind_pr from this chat.

### Chat management (5)

- `list_chats` **(also in dispatcher)** List accessible chats.

- `read_chat` **(also in dispatcher)** Read a chat and its progress.

- `send_to_chat` **(also in dispatcher)** Message another chat.

- `start_chat` **(also in dispatcher)** Start another chat.

- `wait_for_chat` **(also in dispatcher)** Wait for a reply.

### Project board (7)

- `board_add` Create a task.

- `board_claim` Claim a task.

- `board_comment` Add a comment.

- `board_finish` Mark a task complete.

- `board_get` Read a task and its comments.

- `board_list` List tasks.

- `board_release` Give up a claimed task.

### Delegation (2)

- `run_sub_agent` Delegate work to a configured subagent.

- `sub_agent_result` Retrieve a subagent response.

### Secrets (1)

- `request_secret` Ask for a secret through a private input card.

## Dispatcher capabilities

The following entries are exclusive to the dispatcher.

### Projects (5)

- `add_project` Add a folder on the person's computer to Patchwork as a project, so
  chats can be started in it.

- `list_project_files` List the files of a project, or with contains only the ones whose
  path holds that text.

- `list_projects` List the person's projects: each one's name, how many chats it has and
  how many are replying.

- `remove_project` Remove a project from Patchwork and delete its chats.

- `rename_project` Give a project a new name.

### Chats (7)

- `answer_chat` Pass the person's answer on to a chat that is waiting for one. read_chat
  shows what it waits on.

- `delete_chat` Delete a chat and its messages for good.

- `notify_when_done` Have the person told in this conversation when a chat that is
  replying finishes or asks something, without waiting for it.

- `open_chat` Open a chat in Patchwork's window on the person's computer, so it is on
  screen when they get there.

- `rename_chat` Give a chat a new title.

- `set_chat_options` Show or change what a chat runs with: its agent, its model, and its
  access (supervised, auto-edits, auto or full).

- `stop_chat` Stop a chat that is replying, as the person would with its stop button.

### Notifications (2)

- `set_chat_notices` Choose which of a chat's events the person is told about: all, asks
  (only when it asks something), finished (only when it finishes) or off.

- `unmute_all_chats` Have every chat and project the person muted send its notices
  again.

### Tasks (1)

- `list_tasks` List every task and session Patchwork knows of, across all applications:
  chats, their sub agents, background tasks, scheduled tasks, and with outside the agent
  sessions on this computer that Patchwork did not run.

### Navigation (3)

- `open_file` Open a file of a project in the editor of Patchwork's window on the
  computer.

- `open_project` Show a project in Patchwork's window on the computer, with its chats.

- `open_settings` Open Settings in Patchwork's window on the computer, at a section when
  one is named.

### Files (3)

- `send_chat_changes` Send the changes a chat made to its project's files to this
  conversation, as a diff file.

- `send_picture` Send a PNG, JPEG, GIF or WebP picture to this conversation, shown in
  the chat: a project's, or one anywhere on the computer by its whole path, such as one
  an agent made or saved.

- `send_project_file` Send a file of a project to this conversation as a file, text or
  not, up to 8 MB.

### Import-Export (3)

- `export_chat` Send a whole chat to this conversation as a Markdown file: every message
  the person and the agent wrote.

- `import_chats` Bring the chats of another agent app on this computer into Patchwork's
  chat list.

- `scan_imports` List the chats other agent apps left on this computer that Patchwork
  can bring in, by where they come from.

### Gateway (5)

- `gateway_status` Report where each chat app's connection stands, who is paired, and
  the access, project and personality that chats started from a chat app get.

- `make_pairing_code` Make a code that pairs one more account with Patchwork.

- `remove_pairing` Stop someone from using Patchwork from a chat app until they pair
  again.

- `restart_gateway` Reconnect every chat app.

- `set_chat_app_enabled` Turn a chat app's connection on or off.

### Providers (2)

- `install_agent` Install a coding agent's program on the computer, or update it.

- `list_providers` List the coding agents Patchwork can run: whether each is installed,
  its version, whether it is turned on, and its default model.

### Integrations (7)

- `list_agents` List the custom agents the person wrote, which chats can hand work to.

- `list_hooks` List the hook bundles Patchwork can run around its agents' work, and
  whether each is on.

- `list_mcp_servers` List the MCP servers Patchwork gives its agents: whether each is
  on, whether it is connected, its error when it has one, and its tools.

- `remove_mcp_server` Remove an MCP server from Patchwork for good, with what it was set
  up with.

- `restart_mcp_server` Connect an MCP server anew, for when it shows an error or its
  tools are stale.

- `set_hook_enabled` Turn a hook bundle on or off.

- `set_mcp_server_enabled` Turn an MCP server on or off for Patchwork's agents.

### Themes (6)

- `apply_theme` Draw Patchwork in a color scheme: one from list_themes by its id, or
  light, dark, oled or system.

- `delete_theme` Delete a color scheme the person added.

- `list_themes` List the color schemes Patchwork can be drawn in, and which one is drawn
  now.

- `preview_theme` Send a picture of Patchwork drawn in a color scheme to this
  conversation, so the person sees it before it is applied.

- `read_theme` Read one color scheme's colors, to describe it or to change it.

- `save_theme` Save a color scheme you wrote from the person's description, or a changed
  copy of an existing one under its id.

### Patchwork (4)

- `check_for_updates` Look for a newer Patchwork.

- `diagnostics` Report Patchwork's version, whether an update is waiting, how many chats
  there are and how many are replying, where each chat app stands, and the folder its
  logs are in.

- `install_update` Restart Patchwork into an update that is downloaded and ready.

- `list_capabilities` List everything Patchwork can be asked to do from here: each
  capability's id, what it does, its arguments, what it returns, and whether the person
  is asked first.

### Usage (1)

- `usage_limits` Report how much of each agent's subscription usage limit is used and
  when each limit resets, as its provider reports it.

### Settings (2)

- `get_settings` Read Patchwork's settings: all of them, or the one at path, such as
  textSize, density, reduceMotion, notifications or gateway.access.

- `set_setting` Change one setting and save it.

### Extensions (3)

- `list_models` List the models an agent can run, with the reasoning efforts each takes.

- `list_skills` List the skills agents are given, and whether each is on.

- `set_skill_enabled` Turn a skill on or off for the agents started from now on.

### Scheduled (1)

- `set_scheduled_task_enabled` Turn a scheduled task on or off.
