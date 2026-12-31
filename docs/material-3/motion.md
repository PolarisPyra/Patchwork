# Motion

Sources: https://m3.material.io/styles/motion/easing-and-duration/applying-easing-duration, https://m3.material.io/styles/motion/overview/how-it-works

Material 3 has two motion systems: the classic **easing and duration** system and the newer **spring-based motion physics system** (M3 Expressive, May 2025), which is replacing it.

## Easing and duration system

- **Easing** defines how objects start and stop moving (a curve); **duration** is the total animation time.
- M3 easing is more expressive than M2: snappy takeoffs, very soft landings, and slightly longer durations for a gentle rest.
- The **emphasized** easing set is recommended for most transitions; the **standard** set is for quick utility transitions and as a fallback on platforms without emphasized easing (iOS, web).

### Suggested easing and duration pairs

| Easing | Duration | Transition type |
| --- | --- | --- |
| Emphasized | 500ms | Begin and end on screen |
| Emphasized decelerate | 400ms | Enter the screen |
| Emphasized accelerate | 200ms | Exit the screen |
| Standard | 300ms | Begin and end on screen |
| Standard decelerate | 250ms | Enter the screen |
| Standard accelerate | 200ms | Exit the screen |

### Choosing easing type

- **Begin and end on screen**: emphasized; speeds up quickly, rests gently.
- **Enter the screen**: emphasized decelerate; begins at peak velocity, rests gently.
- **Exit permanently**: emphasized accelerate; ends at peak velocity so the element feels unretrievable.
- **Exit temporarily**: emphasized; ends at rest just off screen so the element feels retrievable (e.g. a drawer).

### Choosing duration

- Scale duration with transition size: small areas get short durations, large areas get long ones, for a consistent sense of speed.
- Exits, dismissals, and collapses are shorter (they need less attention); enters and persistent elements are longer.
- Avoid durations so short they become jarring, or so long users feel they are waiting.

## Motion physics system (M3 Expressive)

- Springs replace easing/duration; they feel natural and handle gestures, interruptions, and retargeting seamlessly.
- A spring is defined by **stiffness** (hardness; higher resolves faster), **damping** (how fast bounce wears out; damping 1 removes bounce), and **initial velocity**.
- Two preset **motion schemes**:
  - **Expressive**: Material's opinionated scheme; overshoots final values for bounce. Use for hero moments and key interactions.
  - **Standard**: functional, minimal bounce; use for utilitarian products.
- Most motion in a product should use one scheme; schemes can be swapped per element for emphasis, or a custom scheme created.

### Spring tokens

- Two movement types: **spatial** (position, rotation, size, rounded corners; overshoots and bounces) and **effects** (color, opacity; no overshoot).
- Three speeds each: **default**, **fast**, **slow**.
  - Default: animations partially covering the screen (bottom sheets, expanded nav rail).
  - Fast: small components (switches, buttons) and their color changes.
  - Slow: full-screen animations and content refresh.
- Token naming pattern: `{scheme}.spring.{speed}.{type}`, e.g. `md.sys.motion.spring.fast.spatial`. The scheme is applied at the product level, not inside the token.
- Token values adapt per device class (wearable, phone, tablet) so speed feels right in context.
