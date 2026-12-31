# Color

Sources: https://m3.material.io/styles/color/system/overview, https://m3.material.io/styles/color/system/how-the-system-works, https://m3.material.io/styles/color/roles

## What the color system includes

- Built-in accessible color relationships: e.g. a dark surface tone is algorithmically paired with a light "on" label tone so the UI automatically meets contrast requirements.
- 26+ core color roles (45 including add-ons) assigned to UI elements by emphasis and container type.
- Built-in dark theme: the same roles flip tone between light and dark.
- **Baseline**: the default static color scheme, hand-picked source color, light + dark.
- **Dynamic color**: a single source color (wallpaper or in-app content) generates a full accessible scheme.

## How dynamic color works

1. A **source color** is obtained from a user's wallpaper (user-generated), in-app content (content-based), or hand-picked (baseline uses a hand-picked source).
2. Algorithms (Material Color Utilities) manipulate hue and chroma to generate **five key colors**: primary, secondary, tertiary, neutral, neutral variant.
3. Each key color gets a **tonal palette**: tones numbered 0–100 in steps of 10, plus 95, 98, 99. Lower tone = darker.
4. Tones are assigned to **color roles** using accessible pairings (e.g. tone 40 to primary, tone 100 to on primary), for both light and dark theme.
5. Roles are applied to the UI; changing the source color restyles everything.

## Color space: HCT

- Colors are defined by **hue** (0–360), **chroma** (0 grey to ~120 most vibrant), and **tone** (0 black to 100 white).
- HCT lets hue and chroma change without affecting tone; it is not interchangeable with HSL or RGB values.
- Tone drives contrast: greater tone difference = higher contrast.

## Color role naming

- **Surface**: backgrounds and large, low-emphasis areas.
- **Primary / Secondary / Tertiary**: accent groups for foreground emphasis.
- **Container**: fill colors for foreground elements like buttons; never for text or icons.
- **On X**: text/icons on top of X (e.g. on primary sits on primary).
- **Variant**: lower-emphasis alternative (e.g. outline variant vs outline).

## Accent roles by emphasis

- **Primary**: most important actions and elements (FAB, high-emphasis buttons, active states). Roles: primary, on primary, primary container, on primary container.
- **Secondary**: less prominent elements (filter chips, selected nav icon states, dismissive buttons). Roles: secondary, on secondary, secondary container, on secondary container.
- **Tertiary**: contrasting accents for smaller emphasized elements (badges, notifications, input fields). Roles: tertiary, on tertiary, tertiary container, on tertiary container.
- **Error**: urgency states like an incorrect password. Roles: error, on error, error container, on error container. Error is static: it does not change in dynamic schemes, but still adapts to light/dark.

## Surface roles

- **Surface**: default background color.
- **On surface**: text/icons against any surface or surface container.
- **On surface variant**: lower-emphasis text/icons.
- **Surface container lowest / low / (surface) container / high / highest**: five emphasis levels for containers like cards, sheets, dialogs; useful for hierarchy and nested containers on expanded screens.
- Common pattern: **surface** for the body area, **surface container** for navigation; keep the mapping consistent across breakpoints.
- **Inverse surface / inverse on surface / inverse primary**: selectively reversed colors, e.g. snackbars.
- **Outline**: important boundaries like a text field outline (needs 3:1 against surface).
- **Outline variant**: decorative elements like dividers; also for chips/buttons whose inner content already meets 4.5:1. Don't use outline for dividers or multi-element cards; don't use outline variant to define a target's boundary.

## Add-on roles (use sparingly)

- **Fixed accent colors** (primary/secondary/tertiary fixed and fixed dim): same tone in light and dark theme. Risky for contrast; use only where fixed behavior is wanted.
- **On fixed / on fixed variant**: content colors on fixed accents.
- **Surface dim / surface bright**: keep their relative brightness across both themes instead of inverting like default surface.

## Pairing and layering rules

- Apply colors only in intended pairs/layering orders; improper mappings break contrast, especially with user-controlled contrast.
- The system's accessible pairs provide a minimum **3:1** contrast.
- Example of a good mapping: primary + on primary, or secondary container + on secondary container (stays legible at every contrast level).

## Contrast levels (user-controlled)

- **Standard (default)**: mixed contrast levels to reduce cognitive load.
- **Medium**: minimum 3:1 contrast ratio.
- **High**: 7:1 contrast on essential elements (e.g. card content but not card container).
- Contrast levels apply to both light and dark theme; support them in custom components by using Material color roles and tokens rather than raw colors.
- Accessible tone pairing examples: tones 50/98 give >3:1; tones 30/98 give 7:1.
