# Accessibility

Sources: https://m3.material.io/foundations/overview/principles, https://m3.material.io/foundations/designing/overview, https://m3.material.io/foundations/designing/color-contrast

## Principles

- **Accessibility by default** is a core Material value; requirements are documented across component pages.
- **Honor individuals**: support customization and varying preferences; needs change over time.
- **Learn before, not after**: research with users of diverse abilities before defining solutions.
- **Requirements as a starting point**: WCAG minimums are opportunities; access-driven features (dark mode, TTS) end up serving everyone.
- Designing accessible experiences means translating a visual UI into a text-based, linear experience that maps to code, drawing on WCAG and industry best practices.

## Contrast ratios (W3C recommendations)

| Text type | Required contrast |
| --- | --- |
| Large text (14pt bold / 18pt regular and up) and graphics | At least 3:1 against background |
| Small text | At least 4.5:1 against background |

- Contrast ratios range 1:1 to 21:1 based on relative luminance.
- **Disabled states do not need to meet contrast requirements.**
- Material's color roles build in accessible pairings with a minimum 3:1 for interactive pairs; user-controlled contrast adds medium (3:1) and high (7:1) levels.

## Clustering elements

- Elements clustered together (e.g. a group of buttons) each need **3:1 contrast against the background** so users can distinguish each one.
- Standalone, prominent elements (e.g. a FAB) are already distinguishable and don't need 3:1 against their background.

## Structure, markup, and implementation

- Use standard platform controls and semantic HTML; platform components automatically carry the markup assistive technology needs.
- Prefer native elements (e.g. the standard platform dialog) over non-standard lookalikes, which need extra testing with assistive technology.
- Document accessibility markup in design specs: e.g. Tab moves focus, Space/Enter toggles a switch; show visible focus states for on and off.
- Meet each platform's accessibility standards, including shortcuts and structure.
- Keyboard focus is shown with a ring-like focus indicator; focus states apply to all interactive components (see [state-layers.md](state-layers.md)).
- Color alone shouldn't carry meaning; states use two visual indicators so they remain accessible.
