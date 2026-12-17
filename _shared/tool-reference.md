# Patchwork 26.12.64 tool reference

Patchwork registers 134 chat tools and 64 [dispatcher capabilities](tool-reference-dispatcher.md).
Nine are shared, giving 189 unique names. Shared tools appear once, under chat tools,
and are marked **also in dispatcher**.

Availability depends on the provider, permissions, project and configuration.
This reference excludes external MCP servers and provider-specific tools.

The chat tools are split by area: this page (artifacts, browser, computer, delivery, desktop,
history, media), [development tools](tool-reference-dev.md) (plugins, preview, review, schedule,
session, terminal, upkeep) and [workspace tools](tool-reference-workspace.md) (workspace, chat
management, project board, delegation, secrets).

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

