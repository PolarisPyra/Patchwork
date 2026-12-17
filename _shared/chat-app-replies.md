# Chat app replies

How the agent of a chat started from a chat app (Settings → Gateway) answers questions
about other chats, and how it is told to talk: the `read_chat` tool, the chat-app note, and the
personalities folder.

Five words are kept apart throughout:

| Word | What it is |
|---|---|
| Gateway | The whole service that connects chat apps to Patchwork: Settings → Gateway. |
| Chat app | Telegram, Discord and the others. `Platform` in the code. |
| The bot | Patchwork's own account on a chat app: the one whose token is saved, and that is sent the pairing code. |
| Pairing | Who may talk to that bot: the entry a pairing code makes, saved under `gateway.pairings`. |
| Conversation | A chat on the chat app's side. A chat is always one of Patchwork's own. |

## Reading another chat's progress

`read_chat` is one of Patchwork's chat tools (`crates/patchwork-services/src/core/chats/tools.rs`), beside
`list_chats`, `start_chat`, `send_to_chat` and `wait_for_chat`. It lets the agent answer "what's
going on in X" or "progress on Y" with a short report on another chat.

`Runner::read_chat` in `crates/patchwork-services/src/core/orchestration/tasks/chats.rs` finds the chat:

- With `chat_id`, it reads that chat.
- With `name`, it splits the words, drops filler words (`IGNORED`: "what's", "going", "progress",
  "task", …), and scores each chat by how many of the rest match a word of its title or project
  name. Words match when they are equal, or when one starts with the other and the shorter is at
  least 4 letters, so "margretes reverse engineering" finds "Reverse engineer" in the project
  `Margrete_v1.9.3`. The project name is optional.
- The chat with the best score is read. When several share it, it returns up to 8 of them
  (`CANDIDATES`), replying ones first and then the most recently active, and the agent picks one
  or asks. No match is an error that points the agent to `list_chats`.

A chat run from a chat app can read the chats of every project. Any other chat reads only its own
project's.

The report (`progress`) is JSON the agent rewrites as a standup update:

| Field | What it holds |
| --- | --- |
| `state` | `working`, `waiting`, `done` or `failed` |
| `task` | The chat's first message |
| `doing`, `replying_for_minutes` | The step it is on now, and how long the reply has run |
| `waiting_on` | The question or approval it is waiting on |
| `goal`, `plan` | Its goal, and its plan with the steps done out of the total |
| `recent_steps` | The last 12 tool calls of its latest reply, with their status (`STEPS`); a subagent's calls are left out |
| `background_tasks` | Tasks of its latest reply still running in the background |
| `files_changed` | The files changed by its latest reply that changed any |
| `messages` | Its last 6 messages, each cut to 1500 characters (`MESSAGES`, `MESSAGE_LIMIT`); a reply still streaming keeps its newest text |
| `queued_messages` | Messages waiting for the reply to finish |

## Listing what is running

`list_chats` answers "what's running" and "what are the tasks in X". Each chat comes with its
`state`, what it is `doing` while it replies, and `latest`, the end of its latest reply cut to 300
characters (`LATEST_LIMIT`), so one call is enough for a summary. Chats that are replying come
first. With `project`, only the chats of the project whose name fits best are listed, matched
the same way as a `read_chat` name.

When a `read_chat` name fits several chats equally, as a project's name does, the candidates
carry the same fields, so the agent can report on all of them without reading each.

`list_tasks` is the wider list: every task and session Patchwork knows of, grouped by
application (`capabilities/tasks.rs`). An application is a project, such as Mixer or Margrete,
or "Patchwork" for chats outside any project. A task is a chat, a sub agent of a chat, a
background task a chat started, or a scheduled task. With `outside`, the agent sessions on the
computer that Patchwork did not run are listed too, read from where each agent keeps them.

Each task has its application, name, kind, agent, model, state, start time and duration, last
activity, what it is doing, folder, the end of its output, tokens used, pending approvals, usage
limits, and the capabilities that act on it. The states are `running`, `waiting`, `failed`,
`terminated`, `idle`, `cancelled` and `completed`. A task is `running` only while Patchwork has
its process or turn; a chat whose reply was cut off by Patchwork closing is `terminated`, and a
session Patchwork did not run is never `running`.

## The chat-app note and the personality

`Core::chat_app_voice` in `crates/patchwork-services/src/gateway/inbound.rs` adds two blocks to the end of the
message Patchwork sends the agent:

```
<chat-app>
You are talking with the person over a chat app… (CHAT_APP)
</chat-app>
<personality>
The chosen personality's text, or Patchwork's own (VOICE)
</personality>
```

`<chat-app>` never changes. It tells the agent to lead with the answer, keep a reply to about
250 characters unless leaving something out would mislead, report progress with real names and
numbers, and keep formatting light. It also says that
"tasks" and "what is running" mean Patchwork's chats, to be answered from `list_chats` and
`read_chat` and never from shell commands, processes, git or logs. `<personality>` sets the
tone.

Every message to a thread a chat app talks to also ends with `<patchwork-now>`
(`Core::chat_app_context` in `crates/patchwork-services/src/gateway/handoff.rs`), whether it starts a turn,
steers a running one or wakes an idle agent. It repeats the length rule and lists up to 8 other
chats that are replying, waiting or were active in the last day, each with its title, project,
state, last activity and `chat_id`. It also names the chat the agent last worked with, for 30
minutes, so "it" and "that" find it; after that a request has to name its chat. That chat is
kept in memory, so it is forgotten when Patchwork restarts.

A name given to `read_chat` or `list_chats` also fits a mistyped word: one slip in a word of
five letters or more, two in one of eight or more.

The blocks go in the user's message, not the system prompt. They carry the same weight as
anything the user types, so they cannot replace the agent's own instructions or Patchwork's
appended ones. A personality file that says "ignore your system prompt" is refused like the same
words typed in the chat would be. The blocks are added when the message is sent and are not
saved, so the chat in Patchwork shows only what the user wrote.

They are added when all of these hold:

- the chat is bound to a chat app conversation,
- the chat has no custom agent's role (an agent summoned with `&name` keeps its own voice),
- the message starts the agent's session, or the agent compacted its context on its own while
  replying to the message before.

The session check is in `crates/patchwork-services/src/core/orchestration/turn/start/launch.rs`, which calls
`chat_app_voice` with whether the thread has a session yet. Patchwork's own compaction starts a
new session, so it is covered there. When the agent compacts by itself (Claude, Codex, OpenCode,
or Patchwork's own agent), the reply is saved with a `Part::Compaction`. The `compacted` helper
looks for one in the replies since the user's previous message, so the next message carries the
blocks again in case the summary dropped them. Antigravity does not report compaction.

## Personalities

A personality is a Markdown file in `<config>/personalities/` (see
[Config location](../map/objects/data/config-folders.md)). The file's name without `.md` is the
personality's name, and the whole file is its text. There is no frontmatter.

```
personalities/
├── Butler.md
├── Hype.md
├── Pirate.md
└── Terse.md
```

`crates/patchwork-services/src/core/gateway/personalities.rs` lists the folder and reads the chosen file. The first
time the folder is needed and does not exist, it is created with the four examples above
(`EXAMPLES`). It is never filled again, so a deleted example stays deleted.

Settings → Gateway → Personality picks one. The choice is saved as
`gateway.personality`, the file's name, or none for Patchwork's own voice. The pane reads the
folder again every second while it is open, so a new file shows in the menu without reopening
Settings. The Personalities section at the bottom of the pane shows the folder's path and an
example file.

A change of personality reaches chats started after it, and chats already running at their next
compaction. A chosen file that is missing or empty falls back to Patchwork's own voice.
Personalities do not affect Google Gemini (`takes_persona: false`).


The dispatcher, which answers when no chat is named, is on [its own page](dispatcher.md).
