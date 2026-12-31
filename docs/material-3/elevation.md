# Elevation

Sources: https://m3.material.io/styles/elevation/overview, https://m3.material.io/styles/elevation/applying-elevation, https://m3.material.io/styles/elevation/tokens

Elevation is the distance between two surfaces along the z-axis, measured in density-independent pixels (dp).

## Core ideas

- All surfaces and components have an elevation value; tokens codify the z-axis distance so components appear consistently relative to each other.
- Tokens have **no shadows or color of their own**; each platform determines the specific shadows at each level.
- Elevation is shown as **tonal surface colors or shadows**; M3 prefers color (tone difference) over M2's shadows-everywhere.
- Resting elevation sits on levels **0 to +3**; levels **+4 and +5** are reserved for user-interacted states such as hover and dragged.
- Avoid changing the default resting elevation of Material components. Stick to a small number of levels.
- Elevation lets surfaces move in front of/behind each other, reflect spatial relationships, and focus attention (e.g. a dialog).
- Hovering or interacting typically raises a component by **one level** (e.g. a FAB from level 3 to 4 on hover; all Material buttons raise one level on hover).

## Levels and dp heights

| Level | dp | Typical resting components |
| --- | --- | --- |
| 0 | 0dp | Filled/tonal/outlined buttons, cards (filled, outlined), chips, tabs, lists, icon buttons, navigation rail, segmented buttons, slider, unscrolled app bar |
| 1 | 1dp | Elevated button, elevated card, elevated chips, modal bottom sheet, modal navigation drawer, side sheet |
| 2 | 3dp | Scrolled app bar, menu, navigation bar, rich tooltip, toolbar |
| 3 | 6dp | Date pickers, dialogs (modal), extended FAB, FAB, FAB menu close button, search, time pickers |
| 4 | 8dp | Not assigned as a resting level (interaction states) |
| 5 | 12dp | Not assigned as a resting level (interaction states) |

Surface tint color is deprecated; use elevation level tokens (0–5) instead.

## Depicting elevation

- A surface must show its edges, overlap with other surfaces, and distance from other surfaces.
- **Tonal difference** is the default M3 technique: surfaces use different tone values to separate regions.
- **Shadows**: smaller, sharper shadows = closer proximity; larger, softer shadows = more distance. Less is more; fewer levels give shadows more power to direct attention.
- Use visible shadows to **protect elements** over busy or patterned backgrounds and to **encourage interaction** (elements lifting on focus, selection, or swipe).
- **Scrims**: use the scrim color role at **32% opacity** beneath modals and expanded navigation menus to bring focus.
- Overlapping containment areas or components should use **different color roles** to communicate separation; surface container roles are not tied to elevation.
