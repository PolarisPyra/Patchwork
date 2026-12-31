# Shape

Source: https://m3.material.io/styles/shape/overview-principles

The M3 shape system includes original shapes, a corner radius scale, and built-in shape morphing.

## Corner radius scale

- Rectangular shapes are fully rounded in all corners by default; individual corners can be adjusted for asymmetrical shapes.
- The M3 Expressive update (May 2025) updated the corner radii tokens:
  - **Large** increased to 20dp
  - **Extra large** increased to 32dp
  - **Extra extra large** added at 48dp
  - **Full** replaces "50% of component size" for fully rounded corners
- The scale runs from none (0dp) through extra small, small, medium, large, extra large, extra extra large, to fully rounded.

## Shape library

- M3 has **35 shapes** in its shape set (Figma Design Kit and Jetpack Compose MaterialShapes), expanded from earlier sets with the Expressive update.

## Principles

- **Harmony with type**: shapes echo visual attributes of M3 typography (roundness, weight); use both together for cohesion.
- **Morph shapes to connect function and feeling**: morph to show interaction states (selected button), actions in progress (typing, loading), or environmental changes (sound, temperature, time of day). Consider tap, swipe, scroll, release, and long press.
- **Be bold, embrace tension**: contrasting square and rounded shapes create dynamic, memorable designs; tension can convey states or draw attention.
- **Shape is versatile, not semantic**: don't tie a single meaning to one shape (a wavy loading indicator is not "the" progress symbol).
- **Use abstract shapes sparingly**: shapes without clear purpose add clutter, not delight; don't compromise clarity for visual design.
- **Emphasize aesthetic moments with shape**: graphics, photo cropping, avatar masking, and other non-interactive elements are the most flexible creative uses.
- **Shape can be 2.5D**: combining shape and motion across layers creates an illusion of depth and volume.
