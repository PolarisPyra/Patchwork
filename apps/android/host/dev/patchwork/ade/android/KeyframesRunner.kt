package dev.patchwork.ade.android

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.os.SystemClock
import android.view.View
import android.view.ViewTreeObserver
import android.view.animation.LinearInterpolator
import kotlin.math.min
import kotlin.math.roundToLong

/**
 * One scheduled view-property animation from the guest's `keyframes` property: the property's
 * keyframes, each eight and a third milliseconds after the last before the schedule's speed
 * divides the span, played linearly after `delayMs`.
 *
 * Bit 0 of `flags` clear installs the 64 ms pre-draw stall guard: when a frame takes longer than
 * 64 ms between draws, the playhead moves on by 64 ms over the speed, capped at the duration.
 * Bit 1 is kept in `tickAdjusted` for callers that re-time the playhead on ticks.
 */
class KeyframesRunner(
    private val view: View,
    val property: Int,
    private val frames: FloatArray,
    private val delayMs: Long,
    private val flags: Int,
    private val speed: Float,
    private val apply: (View, Int, Float) -> Unit,
) {
    val tickAdjusted: Boolean = (flags and 2) != 0

    private val guarded = (flags and 1) == 0
    private val durationMs = ((frames.size - 1) * FRAME_MS / speed).roundToLong().coerceAtLeast(1L)
    private val animator = ValueAnimator.ofFloat(0f, 1f)
    private var lastDrawAt = 0L
    private var observer: ViewTreeObserver? = null
    private var preDraw: ViewTreeObserver.OnPreDrawListener? = null

    init {
        if (guarded) {
            animator.addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) = removeGuard()
            })
        }
        animator.duration = durationMs
        animator.startDelay = delayMs
        animator.interpolator = LinearInterpolator()
        animator.addUpdateListener { animation ->
            apply(view, property, sample(animation.animatedFraction))
        }
    }

    /** Starts the animation, or jumps to its last keyframe when motion is reduced. */
    fun start() {
        if (Loom.motionReduced || !ValueAnimator.areAnimatorsEnabled()) {
            apply(view, property, frames[frames.size - 1])
            return
        }
        apply(view, property, frames[0])
        if (guarded) installGuard()
        animator.start()
    }

    /** Stops the animation and its stall guard. */
    fun cancel() {
        animator.cancel()
        removeGuard()
    }

    private fun sample(fraction: Float): Float {
        if (frames.size < 2) {
            return frames[0]
        }
        val position = fraction.coerceIn(0f, 1f) * (frames.size - 1)
        val index = position.toInt().coerceIn(0, frames.size - 2)
        val t = position - index
        return frames[index] + (frames[index + 1] - frames[index]) * t
    }

    private fun installGuard() {
        lastDrawAt = SystemClock.uptimeMillis()
        val vto = view.viewTreeObserver
        val listener = ViewTreeObserver.OnPreDrawListener {
            val now = SystemClock.uptimeMillis()
            val gap = now - lastDrawAt
            lastDrawAt = now
            if (gap > STALL_MS && animator.isRunning) {
                val play = animator.currentPlayTime + (STALL_MS / speed).roundToLong()
                animator.currentPlayTime = min(play, durationMs)
            }
            true
        }
        observer = vto
        preDraw = listener
        vto.addOnPreDrawListener(listener)
    }

    private fun removeGuard() {
        val listener = preDraw ?: return
        val tree = observer?.takeIf { it.isAlive } ?: view.viewTreeObserver
        if (tree.isAlive) tree.removeOnPreDrawListener(listener)
        preDraw = null
        observer = null
    }

    companion object {
        /** The gap between neighbouring keyframes, in milliseconds. */
        const val FRAME_MS = 8.3333f
        /** How long a stalled frame may advance the playhead, in milliseconds. */
        const val STALL_MS = 64L
    }
}
