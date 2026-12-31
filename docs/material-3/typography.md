# Typography

Sources: https://m3.material.io/styles/typography/overview, https://m3.material.io/styles/typography/type-scale-tokens

## Type scale at a glance

- The M3 type scale has **30 type styles**: 15 baseline and 15 emphasized (emphasized added with M3 Expressive, May 2025).
- Five role families: **display, headline, title, body, label**. Each comes in large, medium, small (baseline), with emphasized counterparts.
- Roles are descriptive so type styles map easily to use cases: display for large editorial moments, headline for section headers, title for component labels, body for reading text, label for buttons and small UI text.
- Tokens define font, size, line height, tracking, and weight together (e.g. `display-large`, `body-medium`, `label-small`).

## Baseline vs emphasized

- **Baseline** styles: the standard scale, unchanged from earlier M3.
- **Emphasized** styles: add expression for highlighted moments; clearer hierarchies and prioritized components within a layout.
- Type roles describe relative size (small, medium, large) so they adapt to device or context.
- Roboto Flex can express a range of emotional states but is not part of the type scale itself; Google Sans Flex has six variable axes.

## Fonts

- Default font family: Roboto; variable fonts (Roboto Flex, Roboto Serif, Roboto Mono) allow adjusting axes such as grade, width, weight, slant, and optical size for editorial treatments.
- Available via Google Fonts and implemented in Flutter, Jetpack Compose, MDC-Android, and Material Web.

## Recent updates worth knowing

- **Language script height support** (Aug 2026): the scale can adapt line height automatically based on language script height category (small, medium, large, extra large).
- **Expressive type tokens** (May 2025): emphasize styles via configurable tokens rather than fixed values.

## Practical guidance

- Pick a role family by job (display/headline/title/body/label), then a size within it; avoid mixing sizes ad hoc.
- Use design tokens for type so design, tools, and code stay in sync.
- Emphasized styles are for a few highlighted moments per screen, not for general text.
