# State layers and interaction states

Sources: https://m3.material.io/foundations/interaction/states/overview, https://m3.material.io/foundations/interaction/states/state-layers, https://m3.material.io/foundations/interaction/states/applying-states

States show the interaction status of a component or UI element. States have two visual indicators to ensure accessibility, can be combined (e.g. selection + hover), and should be applied consistently across components.

## The states

- **Enabled**: default styling; communicates an interactive element with strong container/text contrast.
- **Disabled**: communicates an inoperable element; shown through color changes and reduced elevation. Disabled states don't need to meet Material's contrast requirements.
- **Hover**: cursor is over the element; low-emphasis surface overlay that fades in and out.
- **Focused**: element highlighted via keyboard, voice, or other input; higher-emphasis overlay.
- **Pressed**: user tap or click; high-emphasis, triggers a change in composition (ripple overlay; some components also gain elevation).
- **Dragged**: element pressed and moved; low-emphasis overlay so as not to distract; some components (list items, chips, cards) gain elevation.

## State layers

- A state layer is a **semi-transparent covering** on an element that indicates its state, using fixed opacity per state.
- It sits between the **container** and the **content**, and uses the **same color as the content** (the "on color" of the container role). Example: a secondary container button uses on secondary container for its layer; a surface button with primary content uses primary.
- A layer can cover the entire element or appear as a circle over part of it; **only one state layer at a time**.
- State layer size is **40dp**; the interactive target size is **48dp**.

### Opacities

| State | Opacity |
| --- | --- |
| Hover | 8% |
| Focus | 10% |
| Press | 10% |
| Dragged | 16% |

## Which components inherit which states

- **Action, selection, and input components** (buttons, cards, checkboxes, chips, list items, radio buttons, switches, text fields, sliders, pickers) inherit disabled, hover, focus, and pressed states.
- **Communication, containment, and navigation components** (app bars, badges, dialogs, menus, navigation bar/drawer/rail, sheets, tabs, tooltips) do **not** inherit these states as a whole. The actionable components inside them (e.g. an icon button in an app bar) inherit the states, not the container.
- Hover: not inherited by communication/containment/navigation components. Focus: not by app bars, badges, banners, cards, dialogs, nav, sheets. Pressed: not by app bars, badges, bottom navigation, dialogs, menus, sheets, tabs. Dragged: not by buttons or fixed-placement components like app bars.

## Behavior rules

- Only one hover, focus, pressed, or dragged state at a time per layout.
- States combine: a selected chip can also be hovered and focused.
- Disabled components can't be focused, dragged, or pressed and show no state layers.
- Keyboard focus: tabbing to an element shows a ring-like **keyboard focus indicator**; while focused, the element can be acted on with the keyboard.
- If an action is unavailable, hide the component (e.g. don't show a disabled edit FAB).
