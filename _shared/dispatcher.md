# The dispatcher

How a chat app's messages are answered when they name no chat: the dispatcher, the capability
registry, who is asked for each access mode, and what it can and cannot do. The words Gateway,
chat app, bot, pairing and conversation mean what [Chat app replies](chat-app-replies.md) says.
[Dispatcher capabilities](tool-reference-dispatcher.md) lists every capability.


The chat a chat app talks to is a dispatcher. Its agent has no shell, files or web: it is started
with the dispatcher prompt (`chat_tools::DISPATCHER`), every built-in tool off, and Patchwork's own
tool server as the only one. The tools that server lists to a dispatcher are the capabilities in
`crates/patchwork-services/src/core/orchestration/capabilities/`, and nothing else. Work that needs the computer goes
to a chat the dispatcher starts in a project with `start_chat`.

A capability is one row of the table (`table.rs` for the app, `chat_table.rs` for chats,
`control_table.rs` for tasks, the window, files and integrations). The row
holds its id, which is also its tool name, its area, a description for the model, its arguments,
what it returns, the kinds of thing it acts on, its permission, whether it can be taken back,
whether its work goes on after it returns, the events the person hears about later, and its
handler. `list_capabilities` returns the rows, all of them or one area's. Adding a capability is
adding a row and a handler; the tool list, the argument check, the asking and the log follow from
the row.

Every call goes through `registry::invoke`:

1. The id must be in the table. Anything else is answered "Patchwork has no capability …".
2. The arguments must be an object with only the row's arguments, each of its type, and every
   required one given.
3. The permission decides whether the person is asked first (below).
4. The handler runs, and what it returns or the error it failed with goes to the agent as it is.
5. A call that changes something runs once: while it runs, the same call with the same
   arguments is refused, and when it comes again straight after, it is answered with what the
   first one returned instead of running again (`Ran` in `registry.rs`). Reads are not held back.
6. The log gets `chat app ran <id>` or `chat app could not run <id>: <error>`, with the chat and
   the permission. Arguments are not logged, since they hold prompts and settings.
7. The call is added to the last 200 kept in the app state (`gateway.activity`): when, the chat
   app, the pairings in that conversation, the capability, its permission and whether it
   worked. Settings lists the latest under Vault, as "Chat app activity".

## Who is asked, by access mode

The access mode is the dispatcher chat's own, the one in Settings → Gateway (`gateway.access`).
Changing it there, or with `set_setting`, reaches the conversations that already have a dispatcher
with their next message.

| Permission | What it covers | Supervised | Auto-accept edits, Auto, Full access |
|---|---|---|---|
| `read` | Reads only | Runs | Runs |
| `act` | What the person does from the chat list: start, message, stop or answer a chat. The chats ask for themselves, by their own access | Runs | Runs |
| `change` | Changes a setting, a color scheme, a project's name, a chat's options; sends a project file; brings in chats; turns an MCP server or hook bundle on or off | Asks | Runs |
| `confirm` | Cannot be taken back: deleting a chat, a color scheme or a scheduled task, removing a project or an MCP server, removing a pairing, installing an update or an agent, turning a chat app on or off, making a pairing code | Asks | Asks |

A `change` that widens what Patchwork may do also asks outside Supervised (`Ctx::escalate`): the
settings `gateway.access`, `systemPrompts`, `unlimitedSteps`, `turnTokenLimit`
and `integrations`, raising a chat's access with `set_chat_options`, turning an
MCP server or a hook bundle on, adding a folder as a project (its files can then be listed, sent
and worked on), and sending a file whose path looks like it holds secrets (`SECRETS` in
`capabilities/navigate.rs`). A sent file's name keeps only letters, digits, `.`, `-`, `_` and
spaces, because it goes into the chat app's upload request.

The request names the capability and its arguments ("Patchwork: set_setting", "path: textSize,
value: small") and is answered with the platform's Allow and Deny buttons, or in words where it
has none. It is the same request the desktop shows on the dispatcher's chat, so either side can
answer it. A denied call fails with "The user declined this call", and nothing is changed.

## The capabilities

| Area | Capabilities |
|---|---|
| `tasks` | `list_tasks` |
| `chats` | `list_chats`, `read_chat`, `start_chat`, `send_to_chat`, `wait_for_chat`, `stop_chat`, `answer_chat`, `notify_when_done`, `open_chat`, `rename_chat`, `archive_chat`, `set_chat_options`, `delete_chat` |
| `projects` | `list_projects`, `list_project_files`, `add_project`, `rename_project`, `remove_project` |
| `settings` | `get_settings`, `set_setting` |
| `navigation` | `open_project`, `open_file`, `open_settings` |
| `files` | `send_project_file`, `send_picture`, `send_chat_changes` |
| `import-export` | `export_chat`, `scan_imports`, `import_chats` |
| `themes` | `list_themes`, `read_theme`, `preview_theme`, `save_theme`, `apply_theme`, `delete_theme` |
| `usage` | `usage_limits`, `resume_chat_at_reset` |
| `notifications` | `set_chat_notices`, `unmute_all_chats` |
| `gateway` | `gateway_status`, `restart_gateway`, `set_chat_app_enabled`, `make_pairing_code`, `remove_pairing` |
| `providers` | `list_providers`, `install_agent` |
| `integrations` | `list_mcp_servers`, `restart_mcp_server`, `set_mcp_server_enabled`, `remove_mcp_server`, `list_agents`, `list_hooks`, `set_hook_enabled` |
| `extensions` | `list_models`, `list_skills`, `set_skill_enabled` |
| `scheduled` | `list_scheduled_tasks`, `run_scheduled_task`, `set_scheduled_task_enabled`, `delete_scheduled_task` |
| `patchwork` | `list_capabilities`, `diagnostics`, `check_for_updates`, `install_update` |

Mixer, Margrete and any other application the person works on are projects. `list_tasks` with
`application` lists one's tasks; neither application has a task interface of its own for
Patchwork to read, so what Patchwork knows of them is what runs in their projects.

## Settings

`get_settings` reads one setting by its path, such as `textSize` or `notifications.sound`, or all
of them. `set_setting` changes one: the new value is put into a copy of the settings, the copy
must still read as valid settings (a wrong value fails with what the setting accepts), and then it
is saved and the window is told to redraw (`WindowCommand::ReloadSettings`). It returns what the
setting was and what it is now.

Two settings are never shown or changed, because they hold secrets: `terminal.env` and
`gateway.platforms`. Bot tokens and provider keys are encrypted in Patchwork's vault, which no
capability reads.
`LOCKED` in `capabilities/settings.rs` lists the settings a chat app cannot change, each with what
to do instead; projects, for one, go through the project capabilities.

## Color schemes

The dispatcher's own model writes a color scheme from what the person describes, in the format
`read_theme` returns. `save_theme` checks it the way Settings → Appearance does and refuses one
whose text would be hard to read, saying which contrast fell short. `apply_theme` draws Patchwork
in a saved scheme or in `light`, `dark`, `oled` or `system`, and returns what it was drawn in
before, so "switch back" has an id to use.

`preview_theme` sends a picture of the window drawn in a scheme, saved or not, to the
conversation as `preview.png` (`themes/preview.rs`): the chat list, a chat with a message, a reply
and code, the composer, and the scheme's colors. Text is drawn as bars in the colors text has,
since the picture is drawn without fonts. It returns the text that would be hard to read. On a
chat app that takes no files, it fails and says so.

## Usage limits

`usage_limits` returns what each provider last reported, with the reset time the provider gave
and the time now. Where a provider gave no reset time there is none in the answer, and the
dispatcher is told never to work one out. `resume_chat_at_reset` has a chat sent on when its
limit resets.

## The window

`open_chat`, `open_project`, `open_file` and `open_settings` move Patchwork's window on the
computer and raise it (`WindowCommand::OpenChat`, `WindowCommand::Show`). They are done by the desktop
when the event reaches it; the capability returns once it has asked. `open_file` takes a path in
the project or a name: one fitting file is opened, and several are listed for the dispatcher to
ask which.

## Files, exports and imports

`send_project_file` sends a file of a project, text or not, up to 8 MB, to the conversation. A
name that looks like it holds secrets (`.env`, a key, `credentials`, …) asks the person in every
access mode.

`send_picture` sends a PNG, JPEG, GIF or WebP picture, from a project or by its whole path on the
computer, shown in the chat. The file's bytes decide whether it is a picture, not its name. A
picture outside the projects asks the person in every access mode, and none goes from a path
that looks like it holds secrets. A picture over 8 MB is saved again as a JPEG, and scaled to
2560 pixels when that is not enough. Telegram gets pictures through `sendPhoto`, and a picture it
refuses there goes through `sendDocument`.

`send_chat_changes` sends a chat's changes as a diff file, and `export_chat` sends a chat as
Markdown. `scan_imports` counts the chats other agent apps left on the computer and `import_chats`
brings them in.

## Chat apps, agents and integrations

`set_chat_app_enabled` turns a chat app's connection on or off. It can be turned on only when the
tokens it needs are saved in Settings on the computer; no capability reads or takes a token.
`make_pairing_code` makes a pairing code. Both ask the person every time.

`list_providers` lists the agents with whether each is installed and turned on, and
`install_agent` runs an agent's installer after asking. Signing in and API keys stay on the
computer. `list_mcp_servers`, `list_agents` and `list_hooks` list what is set up, without a
server's command arguments, environment or headers, which can hold secrets.

## Updates

`install_update` notes the conversation that asked, returns, downloads and installs the update if
it is not ready yet, and has Patchwork restart once the dispatcher's reply has been sent (`WindowCommand::RestartToUpdate`). When the chat apps are
connected after the restart, the conversation is told Patchwork is back and on which version
(`tell_back_from_update` in `gateway/control.rs`).

## What a dispatcher cannot do

- Run a command, read a file's contents itself or use the web. A chat it starts does that.
- Allow a command, a file change or a plan for another chat. It passes the person's answer on
  with `answer_chat`.
- Read or set a token, a key or the environment of the terminal.
- Set a chat app up: its tokens are entered in Settings on the computer.
- Sign an agent in or enter an API key.
- Ask for a secret: `request_secret` is not listed to it.

## Slash commands

Four are left, for what acts on the conversation itself and needs no model: `/help`, `/new`
(start the conversation over, or `/new <project>` to talk straight to a new chat in a project),
`/stop`, `/clear` (start the conversation over and delete its messages in the chat app; only
Discord deletes them, and in a direct message only Patchwork's own). The buttons under notices send their own (`/answer`, `/mute`, `/resume`). The
others (`/status`, `/running`, `/threads`, `/use`, `/projects`, `/diff`, `/model`, `/agent`,
`/plan`, `/access`, `/unmute`) are gone: sent now, they reach the dispatcher as words, which does
the same through the capabilities. `pass_on` takes the leading slash off a dispatcher's message,
because its agent would otherwise answer `/status` itself, as a command it does not have. A chat
started with `/new <project>` keeps the slash, so its agent's own commands still work.

## Messages that arrive twice

A chat app sends a message again when its connection drops before Patchwork's answer reaches it.
The gateway drops a message whose platform id it has already taken, and, on platforms that give
no id, the same words from the same person within 3 seconds (`repeated` in `gateway/inbound.rs`).
