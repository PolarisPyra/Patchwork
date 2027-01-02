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

The system IME insets animation is the clock. A press shows the keyboard and leaves the composer
the shape it already has. The field grows later, when the draft needs another line. Hide follows
the animation the system starts. There is no second clock.

1. `PatchworkActivity` draws edge to edge (`setDecorFitsSystemWindows(false)`), makes the bar
   strips transparent, holds the first draw via `ViewTreeObserver.OnPreDrawListener` until the
   guest delivers its initial Loom frame, and hides the keyboard with
   `WindowInsetsController.hide(Type.ime())` (deferring `clearFocus()` to `onEnd` while the
   keyboard is visible so clearing focus does not cancel the hide animation).
2. `Drawer` is the window's root view and owns geometry. Its `WindowInsetsAnimation.Callback`:
   - `onPrepare`: tracks the running IME animations and remembers the focused view when the
     first one starts.
   - `onStart`: records the animation's starting upper bound (`bounds.upperBound.bottom`) and
     whether it is opening toward a visible keyboard.
   - `onProgress`: pads the root to the bars/cutout plus the keyboard height for that frame.
     On a cold IME start, an IME can draw its first frame at a pre-inflation height (only the
     nav bar, or before its toolbar strip) and expand mid-animation while the framework keeps
     translating the IME surface down by `imeUpper - rawIme`. Reading the live IME inset from
     `WindowManager.currentWindowMetrics.windowInsets` during opening animations adds any
     mid-animation height growth (`rawIme + (liveIme - imeUpper)`), keeping the composer flush
     with the keyboard's actual top edge instead of stalling under it until `onEnd`.
   - `onEnd`: when the last overlapping IME animation finishes, settles on the final insets
     using the live `currentWindowMetrics` IME height so a mid-animation resize never dips
     back to the stale `rootWindowInsets` before the follow-up `onApplyWindowInsets`.
   - `onApplyWindowInsets`: only settles when no IME animation is running; during `onPrepare`
     Android dispatches the destination insets before the first progress frame, and only
     progress owns geometry until the animation ends. Returns `WindowInsets.CONSUMED`.
3. Tapping the composer lets `EditText` take focus and open the keyboard through the standard
   `InputMethodManager` flow; programmatic focus requests use `InputMethodManager.showSoftInput`
   (falling back to `WindowInsetsController.show(Type.ime())`) so the input connection is bound
   before the IME animation starts instead of racing `checkFocus()` with a dummy connection.
   The composer's shape stays put while empty. The focused `EditText` lets go of focus when the
   hide animation ends, not when it starts, so clearing focus does not cancel the system hide
   animation. A later guest frame that does not change the composer's layout leaves any active
   morph running; a frame that does change it retargets the destination without restarting from
   scratch.
4. The guest marks the composer column with `morph`. On every `onProgress` frame `Drawer` hands
   `Loom.imeProgress` how far the IME inset has moved between the animation's start and end, which
   drives the layout change the guest's new frame asked for: `Morph` (host, `Morph.kt`) snapshots
   the subtree's bounds and paddings before the frame is applied, lays the subtree out at its new
   layout to read where the change ends, and then blends each view's bounds and padding by the
   fraction. The first frame of a gesture starts that blend from the layout on screen, including
   one that arrives after the keyboard has already moved, and catches the keyboard by the end.
   Further frames of the same gesture keep that start. A guest frame that does not touch the
   composer is not measured while the keyboard is moving, so a chat update cannot drop a frame of
   the rise. `Flex` places children through `Morph.bounds` and the morph root measures through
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

The composer is a one-line pill while it is empty, and the taller field once it holds text or
files. The keyboard does not change that shape.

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
