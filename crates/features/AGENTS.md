# UI Rules

Strip out generic AI-generated clutter and decorative chrome. Every element must earn its place.

## Tokens, Color & Typography

- **Design tokens only.** Never hardcode colors or spacing values. Always use theme and design tokens.
- **Strict color budget.** Never use more than 2 colors and 3 shades.
- **Strict type budget.** Use at most 4 type scales and only Regular and Bold font weights.
- **No cliché AI fonts.** Never use Inter, Instrument Serif, Geist, or monospace for standard UI text.
- **No em dashes in UI copy.**

## Layout & Chrome

- **One primary indicator per state.** Never stack multiple active/selected cues on the same element (e.g., do not combine a tinted background, a vertical left accent bar, and a filled checkmark/radio on one row). If a row already has a radio, checkbox, or checkmark, use at most a subtle surface tint; never add a decorative left accent bar.
- **No gratuitous borders or nested chrome.** Use spacing and surface contrast instead of wrapping sections in `1px` borders or card-in-card containers.
- **No dividers.** Separate elements with whitespace and alignment rather than horizontal or vertical divider lines.
- **No pills.** Do not add pill badges or chips for plain metadata; use muted text instead.
- **No micro text below UI components.** If a label is self-explanatory, do not add helper text or subtitles underneath it.
- **No animations or complex line art.** Do not add decorative motion or complex line-art illustrations.
- **Don't wrap primitives in custom decoration.** Use native component states and theme tokens instead of floating accent strips, glowing pills, or extra container boxes.
- **Consistent icons.** Every icon must have a repeatable semantic role. Do not add decorative icons to headings or labels to fill space.
