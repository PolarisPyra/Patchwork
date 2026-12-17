# Workspace chat tools

The chat tools for the workspace, managing chats, the project board, delegation and secrets. The
[tool reference](tool-reference.md) explains the counts and the markings.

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

