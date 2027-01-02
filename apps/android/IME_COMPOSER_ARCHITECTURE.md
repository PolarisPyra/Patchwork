# IME and composer animation pipeline

Verified on SM-S926U (Galaxy S24+, Android 17 / SDK 37, 120 Hz panel) with Perfetto traces
around keyboard open and dismiss, plus the 359.24 DEX/APK analysis recorded in the Desktop
`patchwork-discord-research/phoenix-leyline/LEYLINE.md` notebook.

## Reference: Discord Phoenix

- Phoenix's native activity (`com.discord.nativeapp.MainActivity`, non-exported) installs an
  AndroidX `WindowInsetsAnimationCompat.Callback`; each frame forwards IME height/progress and
  the resting/target state into its native motion host (`nativeSystem(JIIFF)`).
- The saved Phoenix trace holds two `InsetsAnimation: ime` intervals on `com.discord`
  (369.5 ms and 307.7 ms) while that activity is represented.

## Patchwork's pipeline (current)

The system IME insets animation is the clock. A press tells the guest to expand and shows the
keyboard in the same turn, so the shape is requested while a cold input method is still binding.
Hide follows the animation the system starts. There is no second clock.

1. `PatchworkActivity` draws edge to edge (`setDecorFitsSystemWindows(false)`), makes the bar
   strips transparent, and hides the keyboard with `WindowInsetsController.hide(Type.ime())`.
2. `Drawer` is the window's root view and owns geometry. Its `WindowInsetsAnimation.Callback`:
   - `onPrepare`: tracks the running IME animations and remembers the focused view when the
     first one starts.
   - `onProgress`: `fit(insets)` sets the root padding to the bars/cutout plus the animated IME
     bottom inset for that frame, so the guest tree and composer ride the keyboard frame by
     frame.
   - `onEnd`: when the last overlapping IME animation finishes, settles on the final insets.
   - `onApplyWindowInsets`: only settles when no IME animation is running; during `onPrepare`
     Android dispatches the destination insets before the first progress frame, and only
     progress owns geometry until the animation ends. Returns `WindowInsets.CONSUMED`.
3. A press on the composer tells the guest the keyboard is opening and shows it in the same turn.
   The guest switches the composer's shape then, instead of after the keyboard has landed. The
   focused `EditText` lets go of focus when the animation ends, not when it starts: clearing focus
   in the middle of the hide animation cancels the system animation and ends the morph on the spot.
   A cold show can dispatch the destination insets, or cancel its first animation, before any frame
   is drawn. Those updates are ignored. The height on screen stays the one last applied: the
   window's destination insets are not treated as a drop, so the composer does not collapse and
   reopen in the middle of the rise.
4. The guest marks the composer column with `morph`. On every `onProgress` frame `Drawer` hands
   `Loom.imeProgress` how far the IME inset has moved between the animation's start and end, which
   drives the layout change the guest's new frame asked for: `Morph` (host, `Morph.kt`) snapshots
   the subtree's bounds and paddings before the frame is applied, lays the subtree out at its new
   layout to read where the change ends, and then blends each view's bounds and padding by the
   fraction. A frame that arrives after the keyboard has already moved starts that blend from the
   layout still on screen and catches the keyboard by the end, instead of jumping to the current
   fraction. A guest frame that does not touch the composer is not measured while the keyboard is
   moving, so a chat update cannot drop a frame of the rise. `Flex` places children through `Morph.bounds` and the morph root measures through
   `Morph.rootHeight`, so the composer's own box changes height and its field, buttons and chip
   move to their new places while the root stays on the keyboard's bottom padding. The animation
   ends (`Loom.imeEnd`) on `onEnd`, which restores the new layout exactly and lets the morph root
   report its settled size to the guest again.
5. `settleInsets` pads to the final insets and reports IME visibility. Host-reported layout/size
   (`motion_declare`) supplies the composer height to the undo toast and the image-content size
   to pan bounds.

The composer has no spring of its own: every position is a function of the running insets
animation's fraction, so it freezes and reverses with it. With Reduce motion on, the inset
animation is instant and the morph finishes in the same frame.

The composer is expanded while the keyboard is up or while it holds text or files, and is a
one-line pill otherwise.

A text view whose padding, ellipsis, line count or size changes loses its `Layout` until the next
traversal, and a touch that ends in between crashes in `Editor.onTouchUpEvent` (it sets the
selection to -1). Every such change the morph makes per frame rebuilds the view's layout at its
current size at once (`Loom.relayoutNow`), so input is never handled against a view without one.

## Measured profile (warm IME, three open/dismiss cycles)

Frame = one `Choreographer#doFrame` on the app main thread overlapping `InsetsAnimation: ime`.

| Direction | Frames | avg | p95 | max | over 8.33 ms | frame spacing avg / max |
|---|---|---|---|---|---|---|
| open | 132 | 3.09 ms | 4.04 ms | 5.11 ms | 0 | 8.35 / 9.15 ms |
| dismiss | 114 | 2.56 ms | 3.66 ms | 5.75 ms | 0 | 8.34 / 9.80 ms |

- Per-frame cost of our own callback: `onProgress` 0.10 ms avg (0.25 max) for `fit`; the
  settle frame's `onEnd` + `settleInsets` is ~0.4 ms (`Loom.send` 0.08 ms, `fit` 0.04 ms).
- A full measure+layout+draw of the view tree costs ~3.4 ms and runs on frames where the new
  IME height changes the padding (about two thirds of the frames), so those frames land at
  4 to 5.5 ms.
- `setRequestedFrameRate` was removed from the IME start/end path: three calls cost 0.43 to
  0.62 ms on the settle frame, and the trace cadence is 8.34 ms either way. The drawer/back
  gesture keeps its existing frame-rate request.
- Cold first open in a process: the framework adds its own `dispatchApplyInsets`,
  `relayoutWindow` and heavier `insets_animation` work to the settle frame, which pushes that
  one frame to 9.3 to 9.5 ms. Every subsequent open settles at 4.6 to 5.7 ms. This is
  system-side IME warm-up, not app work.
- Remaining late presents in the warm trace are attributed by FrameTimeline to Display HAL and
  SurfaceFlinger; one open frame is marked App Deadline Missed with a 4.7 ms main thread and
  2.7 ms RenderThread draw plus 1.0 ms Vulkan finish, overlapping GPU completion.

## Checks

`cargo fmt --all -- --check`, `cargo clippy -p patchwork-android -p loom-android -p loom-core
--all-targets -- -D warnings`, the Android-target clippy for `patchwork-android` and
`loom-android`, `./gradlew compileDebugKotlin`, `./gradlew minifyReleaseWithR8` and
`git diff --check`.
