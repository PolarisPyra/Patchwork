# Dispatcher capabilities

What a chat app's dispatcher can do, by area. Those also offered as chat tools are listed once, in the
[tool reference](tool-reference.md). [The dispatcher](dispatcher.md) explains who is asked and how.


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

- `check_for_updates` Look for a newer Patchwork, without downloading it.

- `diagnostics` Report Patchwork's version, whether an update is waiting, how many chats
  there are and how many are replying, where each chat app stands, and the folder its
  logs are in.

- `install_update` Download and install the update `check_for_updates` found, if it is not ready yet, and restart Patchwork into it.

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
