# GPUI Kit: Components

Built from <https://gpui-kit.com/component/> and <https://gpui-kit.com/llms.txt> on 2026-11-28. Content from GPUI Kit (<https://gpui-kit.com>), CC BY 4.0 (<https://creativecommons.org/licenses/by/4.0/>); reorganised into one list, with the module paths added.

Patchwork builds on gpui-kit **0.11** (`gpui::component::*` for styled components, `gpui::base::*` for unstyled behaviour). The site documents the latest release, so a component or builder it shows may not exist in 0.11. The **0.11** column gives the module that holds it in the 0.11 crate; "not in 0.11" means no module for it was found. Before using a component, read its page (append `.md` to its URL for plain Markdown) and its source in `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-component-0.11.0/src/`.

## Basic Components

| Component | What it is | 0.11 |
| --- | --- | --- |
| [Accordion](https://gpui-kit.com/component/accordion/) | The accordion uses collapse internally to make it collapsible. | `gpui::component::accordion` |
| [Alert](https://gpui-kit.com/component/alert/) | Displays a callout for user attention. | `gpui::component::alert` |
| [Attachment](https://gpui-kit.com/component/attachment/) | A composable file and media attachment surface with lifecycle states, previews, and actions. | `gpui::component::attachment` |
| [Avatar](https://gpui-kit.com/component/avatar/) | Displays a user avatar image with fallback options. | `gpui::component::avatar` |
| [Badge](https://gpui-kit.com/component/badge/) | A red dot that indicates the number of unread messages, status, or other notifications. | `gpui::component::badge` |
| [Bubble](https://gpui-kit.com/component/bubble/) | A composable chat surface for text, rich content, and reaction controls. | `gpui::component::bubble` |
| [Button](https://gpui-kit.com/component/button/) | Displays a button or a component that looks like a button. | `gpui::component::button` |
| [Checkbox](https://gpui-kit.com/component/checkbox/) | A control that allows the user to toggle between checked and not checked. | `gpui::component::checkbox` |
| [Collapsible](https://gpui-kit.com/component/collapsible/) | An interactive element which expands/collapses. | `gpui::component::collapsible` |
| [DropdownButton](https://gpui-kit.com/component/dropdown_button/) | A DropdownButton is a combination of a button and a trigger button. It allows us to display a dropdown menu when the trigger is clicked, but the left Button can still respond to independent events. | `gpui::component::button` |
| [Icon](https://gpui-kit.com/component/icon/) | Display SVG icons with various sizes, colors, and transformations. | `gpui::component::icon` |
| [Image](https://gpui-kit.com/component/image/) | Display embedded, local, and remote images with sizing, loading, and error states. | `gpui::img` |
| [Kbd](https://gpui-kit.com/component/kbd/) | Displays keyboard shortcuts with platform-specific formatting. | `gpui::component::kbd` |
| [Label](https://gpui-kit.com/component/label/) | Text labels for form elements with highlighting and styling options. | `gpui::component::label` |
| [Marker](https://gpui-kit.com/component/marker/) | A compact composable row for conversation status, notifications, loading, and separators. | `gpui::component::marker` |
| [Message](https://gpui-kit.com/component/message/) | Compose sender identity, metadata, rich content, and actions into an aligned chat message. | `gpui::component::message` |
| [MessageScroller](https://gpui-kit.com/component/message-scroller/) | A virtualized message list with tail following, history insertion, unread navigation, and customizable jump controls. | `gpui::component::message_scroller` |
| [Pagination](https://gpui-kit.com/component/pagination/) | Pagination with page navigation, next and previous links. | `gpui::component::pagination` |
| [Progress](https://gpui-kit.com/component/progress/) | Displays an indicator showing the completion progress of a task, typically displayed as a progress bar or circular indicator. | `gpui::component::progress` |
| [Questionnaire](https://gpui-kit.com/component/questionnaire/) | A composable multi-step questionnaire with choice, freeform, validation, and navigation support. | `gpui::component::questionnaire` |
| [Radio](https://gpui-kit.com/component/radio/) | A set of checkable buttons—known as radio buttons—where no more than one of the buttons can be checked at a time. | `gpui::component::radio` |
| [Rating](https://gpui-kit.com/component/rating/) | A simple interactive star rating component. | `gpui::component::rating` |
| [Skeleton](https://gpui-kit.com/component/skeleton/) | Use to show a placeholder while content is loading. | `gpui::component::skeleton` |
| [Slider](https://gpui-kit.com/component/slider/) | A control that allows the user to select values from a range using a draggable thumb. | `gpui::component::slider` |
| [Spinner](https://gpui-kit.com/component/spinner/) | Displays an animated loading showing the completion progress of a task. | `gpui::component::spinner` |
| [Stepper](https://gpui-kit.com/component/stepper/) | A step-by-step progress for users to navigate through a series of steps or stages. | `gpui::component::stepper` |
| [Switch](https://gpui-kit.com/component/switch/) | A control that allows the user to toggle between checked and not checked. | `gpui::component::switch` |
| [Tag](https://gpui-kit.com/component/tag/) | A short item that can be used to categorize or label content. | `gpui::component::tag` |
| [TextView](https://gpui-kit.com/component/text-view/) | Renders Markdown and HTML text with optional custom Markdown plugins. | `gpui::component::text` |
| [Toggle](https://gpui-kit.com/component/toggle/) | A button-style toggle component for binary on/off or selected states. | `gpui::component::button` |
| [Tooltip](https://gpui-kit.com/component/tooltip/) | Display helpful information on hover or focus, with support for keyboard shortcuts and custom content. | `gpui::component::tooltip` |

## Form Components

| Component | What it is | 0.11 |
| --- | --- | --- |
| [Input](https://gpui-kit.com/component/input/) | Text input component with validation, masking, and various features. | `gpui::component::input` |
| [Textarea](https://gpui-kit.com/component/textarea/) | Multi-line text input with fixed rows, soft wrapping, and auto-grow. | `gpui::component::input` |
| [Editor](https://gpui-kit.com/component/editor/) | Source-code editor with syntax highlighting, gutter, folding, and decorations. | `gpui::component::input` |
| [Select](https://gpui-kit.com/component/select/) | Displays a list of options for the user to pick from—triggered by a button. | `gpui::component::select` |
| [Combobox](https://gpui-kit.com/component/combobox/) | An autocomplete input paired with a searchable dropdown list. | `gpui::component::combobox` |
| [NumberInput](https://gpui-kit.com/component/number-input/) | Number input component with increment/decrement controls and numeric formatting. | `gpui::component::input` |
| [DatePicker](https://gpui-kit.com/component/date-picker/) | A date picker component for selecting single dates or date ranges with calendar interface. | `gpui::component::time` |
| [TimeField](https://gpui-kit.com/component/time-field/) | A segmented input for a time of day, on a 24-hour or 12-hour clock. | `gpui::component::time` |
| [OtpInput](https://gpui-kit.com/component/otp-input/) | One-time password input component with multiple fields, auto-focus, and paste handling. | `gpui::component::input` |
| [Speech](https://gpui-kit.com/component/speech/) | Dictate text from the microphone through the system speech recognizer or any recognizer the application provides. | `gpui::component::speech` |
| [ColorPicker](https://gpui-kit.com/component/color-picker/) | A comprehensive color selection interface with support for multiple color formats, presets, and alpha channel. | `gpui::component::color_picker` |
| [Form](https://gpui-kit.com/component/form/) | Flexible form container with support for field layout, validation, and multi-column layouts. | `gpui::component::form` |

## Layout Components

| Component | What it is | 0.11 |
| --- | --- | --- |
| [DescriptionList](https://gpui-kit.com/component/description-list/) | Use to display details with a tidy layout for key-value pairs. | `gpui::component::description_list` |
| [GroupBox](https://gpui-kit.com/component/group-box/) | A styled container element with an optional title to group related content together. | `gpui::component::group_box` |
| [Root](https://gpui-kit.com/component/root/) | Use the Root view to enable themes, notifications, dialogs, and other GPUI Component features in a window. | `gpui::component::root` |
| [Theme](https://gpui-kit.com/component/theme/) | Customize colors, typography, radii, and light or dark appearance with the GPUI Component theme system. | `gpui::component::theme` |
| [Dialog](https://gpui-kit.com/component/dialog/) | A dialog dialog for displaying content in a layer above the app. | `gpui::component::dialog` |
| [Notification](https://gpui-kit.com/component/notification/) | Display toast notifications that appear at the top right of the window with auto-dismiss functionality. | `gpui::component::notification` |
| [Popover](https://gpui-kit.com/component/popover/) | A floating overlay that displays rich content relative to a trigger element. | `gpui::component::popover` |
| [Resizable](https://gpui-kit.com/component/resizable/) | A flexible panel layout system with draggable resize handles and adjustable panels. | `gpui::component::resizable` |
| [Scrollable](https://gpui-kit.com/component/scrollable/) | Scrollable container with custom scrollbars, scroll tracking, and virtualization support. | `gpui::component::scroll` |
| [Sheet](https://gpui-kit.com/component/sheet/) | A sliding panel that appears from the edges of the screen for displaying content. | `gpui::component::sheet` |
| [Sidebar](https://gpui-kit.com/component/sidebar/) | A composable, themeable and customizable sidebar component for navigation and content organization. | `gpui::component::sidebar` |
| [StatusBar](https://gpui-kit.com/component/status-bar/) | A horizontal status bar with left, center, and right regions, usually placed at the bottom of a window or pane. | `gpui::component::status_bar` |
| [Toolbar](https://gpui-kit.com/component/toolbar/) | A transparent, sizable container for commands in headers, tab panels, and custom surfaces. | `gpui::component::toolbar` |

## Advanced Components

| Component | What it is | 0.11 |
| --- | --- | --- |
| [Diff](https://gpui-kit.com/component/diff/) | Readonly unified and Git diff display for code review, merge conflicts and source previews. | `gpui::component::diff` |
| [Calendar](https://gpui-kit.com/component/calendar/) | A flexible calendar component for displaying months, navigating dates, and selecting single dates or date ranges. | `gpui::component::time` |
| [Carousel](https://gpui-kit.com/component/carousel/) | A composable carousel for browsing related content. | `gpui::component::carousel` |
| [Command](https://gpui-kit.com/component/command/) | A command palette — a filtered list of commands and quick actions. | `gpui::component::command` |
| [Chart](https://gpui-kit.com/component/chart/) | Beautiful charts and graphs for data visualization including line, bar, area, pie, radar, candlestick, and sankey charts. | `gpui::component::chart` |
| [List](https://gpui-kit.com/component/list/) | A flexible list component that displays a series of items with support for sections, search, selection, and infinite scrolling. | `gpui::component::list` |
| [Menu](https://gpui-kit.com/component/menu/) | Context menus and popup menus with support for icons, shortcuts, submenus, and various menu item types. | `gpui::component::menu` |
| [Settings](https://gpui-kit.com/component/settings/) | A settings UI with grouped setting items and pages. | `gpui::component::setting` |
| [DataTable](https://gpui-kit.com/component/data-table/) | High-performance data table with virtual scrolling, sorting, filtering, and column management. | `gpui::component::table` |
| [Dock](https://gpui-kit.com/component/dock/) | Production-ready dock layouts with styled tabs, split panes, edge docks, and persistent state. | `gpui::component::dock` |
| [GridLayout](https://gpui-kit.com/component/grid-layout/) | A grid whose items the user drags and resizes into place. | `gpui::component::grid_layout` |
| [Tabs](https://gpui-kit.com/component/tabs/) | A set of layered sections of content—known as tab panels—that are displayed one at a time. | `gpui::component::tab` |
| [Tree](https://gpui-kit.com/component/tree/) | A hierarchical tree view component for displaying and navigating tree-structured data. | `gpui::component::tree` |
| [VirtualList](https://gpui-kit.com/component/virtual-list/) | High-performance virtualized list component for rendering large datasets with variable item sizes. | `gpui::component::virtual_list` |

## Other components and utilities

| Component | What it is | 0.11 |
| --- | --- | --- |
| [AlertDialog](https://gpui-kit.com/component/alert-dialog/) | A modal dialog that interrupts the user with important content and expects a response. | `gpui::component::dialog` |
| [Clipboard](https://gpui-kit.com/component/clipboard/) | A button component that helps you copy text or other content to your clipboard. | `gpui::component::clipboard` |
| [Empty](https://gpui-kit.com/component/empty/) | Composable empty states with media, text, actions, and custom content. | `gpui::component::empty` |
| [Focus Trap](https://gpui-kit.com/component/focus-trap/) | A utility element that traps keyboard focus within a container, preventing Tab navigation from escaping. | `gpui::base::focus_trap` |
| [HoverCard](https://gpui-kit.com/component/hover-card/) | A floating overlay that displays rich content when hovering over a trigger element. | `gpui::component::hover_card` |
| [Input Group](https://gpui-kit.com/component/input-group/) | Combine inputs and textareas with text, icons, buttons, and toolbars. | `gpui::component::input` |
| [Plot](https://gpui-kit.com/component/plot/) | A low-level plotting library for creating custom charts and data visualizations. | `gpui::component::plot` |
| [Shimmer](https://gpui-kit.com/component/shimmer/) | Theme-aware loading text with configurable sweep timing, spread, direction, and reduced-motion behavior. | `gpui::component::shimmer` |
| [Table](https://gpui-kit.com/component/table/) | A basic table component for directly rendering tabular data. | `gpui::component::table` |
| [TitleBar](https://gpui-kit.com/component/title-bar/) | A custom window title bar component with window controls and custom content support. | `gpui::component::title_bar` |

## Base primitives (`gpui::base`)

Unstyled behaviour the components above are built from. Use one directly only when no styled component fits.

| Primitive | What it is | 0.11 |
| --- | --- | --- |
| [Accordion](https://gpui-kit.com/base/primitives/accordion/) | A disclosure group composed from independently styleable header, trigger, and panel parts. | `gpui::base::accordion` |
| [Alert Dialog](https://gpui-kit.com/base/primitives/alert-dialog/) | A modal confirmation surface for actions that need an explicit decision. | `gpui::base::dialog` |
| [Avatar](https://gpui-kit.com/base/primitives/avatar/) | An image with composable fallback content for a person or entity. | `gpui::base::avatar` |
| [Button](https://gpui-kit.com/base/primitives/button/) | An unstyled, accessible pressable with semantic state and keyboard activation. | `gpui::base::button` |
| [Calendar](https://gpui-kit.com/base/primitives/calendar/) | A state-driven date grid with selection matchers and custom item rendering. | `gpui::base::calendar` |
| [Checkbox](https://gpui-kit.com/base/primitives/checkbox/) | A controlled tri-state check control with a separately styled indicator. | `gpui::base::checkbox` |
| [Collapsible](https://gpui-kit.com/base/primitives/collapsible/) | A composable region that shows or hides content without prescribing its trigger styling. | `gpui::base::collapsible` |
| [Color Picker](https://gpui-kit.com/base/primitives/color-picker/) | State and interaction foundations for selecting colors in a custom picker UI. | `gpui::base::color_picker` |
| [Combobox](https://gpui-kit.com/base/primitives/combobox/) | A text input paired with keyboard-navigable suggestions and selection behavior. | `gpui::base::combobox` |
| [Date Picker](https://gpui-kit.com/base/primitives/date-picker/) | A focus-aware date input that composes calendar behavior with a popup. | `gpui::base::date_picker` |
| [Dialog](https://gpui-kit.com/base/primitives/dialog/) | A composable modal surface with focus management, backdrop, title, and close parts. | `gpui::base::dialog` |
| [Editor](https://gpui-kit.com/base/primitives/editor/) | An unstyled source-code editor with language, gutter, folding, and decoration support. | `gpui::base::input` |
| [Grid Layout](https://gpui-kit.com/base/primitives/grid-layout/) | A grid whose items the user drags and resizes, with the layout model and its arithmetic. | `gpui::base::grid_layout` |
| [Hover Card](https://gpui-kit.com/base/primitives/hover-card/) | A delayed floating card associated with a pointer or keyboard trigger. | `gpui::base::hover_card` |
| [Input](https://gpui-kit.com/base/primitives/input/) | An unstyled single-line text input with masking, validation, and number stepping. | `gpui::base::input` |
| [Link](https://gpui-kit.com/base/primitives/link/) | An accessible link-like control with application-defined styling. | `gpui::base::link` |
| [Nav Stack](https://gpui-kit.com/base/primitives/nav-stack/) | A navigation stack of views with push, pop, forward, and replace, and an animatable transition lifecycle. | `gpui::base::nav_stack` |
| [Number Input](https://gpui-kit.com/base/primitives/number-input/) | A numeric input with reusable increment, decrement, and step behavior. | `gpui::base::input` |
| [OTP Input](https://gpui-kit.com/base/primitives/otp-input/) | A multi-cell one-time-code input driven by a shared text state. | `gpui::base::input` |
| [Pagination](https://gpui-kit.com/base/primitives/pagination/) | A controlled page navigator with explicit current and total page state. | `gpui::base::pagination` |
| [Popover](https://gpui-kit.com/base/primitives/popover/) | An anchored floating surface with controlled or internally managed open state. | `gpui::base::popover` |
| [Popup](https://gpui-kit.com/base/primitives/popup/) | A low-level trigger and anchored floating-content host. | `gpui::base::popup` |
| [Progress](https://gpui-kit.com/base/primitives/progress/) | Composable track and indicator parts for reporting task completion. | `gpui::base::progress` |
| [Radio](https://gpui-kit.com/base/primitives/radio/) | A controlled single-choice item with selectable and disabled semantics. | `gpui::base::radio` |
| [Radio Group](https://gpui-kit.com/base/primitives/radio-group/) | Groups radio items and provides keyboard navigation for a single selection. | `gpui::base::radio_group` |
| [Resizable](https://gpui-kit.com/base/primitives/resizable/) | Panel groups and resize handles for user-adjustable split layouts. | `gpui::base::resizable` |
| [Scrollbar](https://gpui-kit.com/base/primitives/scrollbar/) | Add a styled, animated scrollbar to GPUI scroll views, lists, and custom viewports. | `gpui::base::scrollbar` |
| [Select](https://gpui-kit.com/base/primitives/select/) | A button-like selection control backed by an anchored, keyboard-navigable popup. | `gpui::base::select` |
| [Sheet](https://gpui-kit.com/base/primitives/sheet/) | A modal surface that enters from an edge while managing dismissal and focus. | `gpui::base::sheet` |
| [Slider](https://gpui-kit.com/base/primitives/slider/) | A state-driven range input with independently styleable track, indicator, and thumb. | `gpui::base::slider` |
| [Switch](https://gpui-kit.com/base/primitives/switch/) | A controlled on/off control with separately styleable track and thumb. | `gpui::base::switch` |
| [Table](https://gpui-kit.com/base/primitives/table/) | Semantic table primitives for composing headers, bodies, rows, and cells. | `gpui::base::table` |
| [Tabs](https://gpui-kit.com/base/primitives/tabs/) | A tab list and accessible tab controls with controlled selection. | `gpui::base::tabs` |
| [Textarea](https://gpui-kit.com/base/primitives/textarea/) | An unstyled multi-line text field with fixed rows or auto-grow behavior. | `gpui::base::input` |
| [Time Field](https://gpui-kit.com/base/primitives/time-field/) | A segmented time-of-day editor with a complete keyboard model and 24- or 12-hour clocks. | `gpui::base::time_field` |
| [Toast](https://gpui-kit.com/base/primitives/toast/) | A managed, animated stack of temporary status messages. | `gpui::base::toast` |
| [Toggle](https://gpui-kit.com/base/primitives/toggle/) | A controlled two-state pressable for persistent choices such as formatting. | `gpui::base::button` |
| [Toggle Group](https://gpui-kit.com/base/primitives/toggle-group/) | Coordinates a set of toggle controls as a single- or multiple-selection group. | `gpui::base::toggle_group` |
| [Tooltip](https://gpui-kit.com/base/primitives/tooltip/) | A delayed, positioned description associated with a trigger element. | `gpui::base::tooltip` |
| [Tree](https://gpui-kit.com/base/primitives/tree/) | A virtualized hierarchical list with explicit expansion and selection state. | `gpui::base::tree` |

## Base infrastructure

| Page | What it is |
| --- | --- |
| [Dock](https://gpui-kit.com/base/dock/) | A dockable workspace — splits, tab groups, and edge docks — whose layout is pure data and whose appearance is entirely yours. |
| [Getting Started](https://gpui-kit.com/base/getting-started/) | Install, initialize, and render your first gpui-base control. |
| [History](https://gpui-kit.com/base/history/) | Browser-style navigation trails and grouped undo/redo transactions for application state. |
| [Motion](https://gpui-kit.com/base/motion/) | Typed transitions, springs, keyframes, presence, stagger, and reduced-motion behavior in gpui-base. |
| [Plot](https://gpui-kit.com/base/plot/) | Unstyled plotting in gpui-base — scales, shapes, axes, the Plot element, and hover tracking — for building charts in any design system. |
| [Primitives](https://gpui-kit.com/base/primitives/) | The complete catalog of user-facing gpui-base primitives. |
| [Text Selection](https://gpui-kit.com/base/text-selection/) | Add native window-level text selection to plain text and custom GPUI participants. |
| [TextView](https://gpui-kit.com/base/text-view/) | Render selectable Markdown and HTML directly with gpui-base. |
| [VirtualList](https://gpui-kit.com/base/virtual-list/) | Render a hundred thousand differently sized rows by drawing only the ones on screen. |
