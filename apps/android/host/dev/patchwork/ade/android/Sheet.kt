package dev.patchwork.ade.android

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * A panel the guest marks with a `sheet` property, which rises from the bottom of the screen
 * when it appears and follows the finger down. Let go far enough or fast enough and it slides
 * away and the guest hears `dismiss`; otherwise it settles back. The scrim is the view before
 * the panel in its parent, and fades as the panel goes.
 */
class Sheet(private val panel: Flex, private val id: Long) {
    private val slop: Int = ViewConfiguration.get(panel.context).scaledTouchSlop
    private val density: Float = panel.resources.displayMetrics.density
    private var settle: ValueAnimator? = null
    private var velocity: VelocityTracker? = null
    private var downX = 0f
    private var downY = 0f
    private var startY = 0f
    private var tracking = false
    private var dragging = false
    private var risen = false
    private var gone = false

    init {
        panel.visibility = View.INVISIBLE
        panel.addOnLayoutChangeListener { _, _, t, _, b, _, _, _, _ ->
            if (!risen && b > t) {
                risen = true
                panel.visibility = View.VISIBLE
                place((b - t).toFloat())
                settleTo(0f, RISE_MS, false)
            }
        }
    }

    private fun scrim(): View? {
        val parent = panel.parent as? ViewGroup ?: return null
        val at = parent.indexOfChild(panel)
        return if (at > 0) parent.getChildAt(at - 1) else null
    }

    private fun place(y: Float) {
        panel.translationY = y
        val scrim = scrim()
        val height = panel.height
        if (scrim != null && height > 0) {
            scrim.alpha = max(0f, min(1f, 1f - y / height))
        }
    }

    private fun stopSettling() {
        settle?.let {
            it.cancel()
            settle = null
        }
    }

    private fun settleTo(target: Float, ms: Long, away: Boolean) {
        stopSettling()
        val animator = ValueAnimator.ofFloat(panel.translationY, target)
        animator.duration = ms
        animator.interpolator = EASE
        animator.addUpdateListener { a -> place(a.animatedValue as Float) }
        if (away) {
            animator.addListener(
                object : AnimatorListenerAdapter() {
                    private var cancelled = false

                    override fun onAnimationCancel(animation: Animator) {
                        cancelled = true
                    }

                    override fun onAnimationEnd(animation: Animator) {
                        if (!cancelled) {
                            Loom.send(id, Loom.DISMISS, null, 0f, 0f)
                        }
                    }
                }
            )
        }
        settle = animator
        animator.start()
    }

    /** Whether the panel takes the gesture from its children. */
    fun intercept(event: MotionEvent): Boolean {
        return track(event)
    }

    /** Whether the panel used `event`, which its children left to it. */
    fun touch(event: MotionEvent): Boolean {
        val taken = track(event)
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            return !gone
        }
        return taken || tracking
    }

    private fun track(event: MotionEvent): Boolean {
        if (gone) {
            return false
        }
        val x = event.rawX
        val y = event.rawY
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                velocity?.recycle()
                val tracker = VelocityTracker.obtain()
                velocity = tracker
                tracker.addMovement(event)
                downX = x
                downY = y
                tracking = !scrollsUp(panel, event.x, event.y)
                dragging = false
                return false
            }
            MotionEvent.ACTION_MOVE -> {
                if (!tracking) {
                    return false
                }
                velocity?.addMovement(event)
                if (!dragging && !begin(x, y)) {
                    return false
                }
                place(max(0f, y - startY))
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!dragging) {
                    tracking = false
                    return false
                }
                dragging = false
                tracking = false
                var speed = 0f
                val tracker = velocity
                if (event.actionMasked == MotionEvent.ACTION_UP && tracker != null) {
                    tracker.addMovement(event)
                    tracker.computeCurrentVelocity(1000)
                    speed = tracker.yVelocity / density
                }
                val height = panel.height.toFloat()
                val away =
                    event.actionMasked == MotionEvent.ACTION_UP &&
                        (speed > FLING_DP ||
                            (speed >= -FLING_DP && panel.translationY > height * AWAY))
                if (away) {
                    gone = true
                    settleTo(height, SETTLE_MS, true)
                } else {
                    settleTo(0f, SETTLE_MS, false)
                }
                return true
            }
            else -> return false
        }
    }

    private fun begin(x: Float, y: Float): Boolean {
        val dx = x - downX
        val dy = y - downY
        if (abs(dx) > slop && abs(dx) > abs(dy)) {
            tracking = false
            return false
        }
        if (dy < -slop) {
            tracking = false
            return false
        }
        if (dy <= slop) {
            return false
        }
        stopSettling()
        dragging = true
        startY = y - panel.translationY
        panel.parent?.requestDisallowInterceptTouchEvent(true)
        return true
    }

    private companion object {
        private const val FLING_DP = 800f
        private const val AWAY = 0.3f
        private const val RISE_MS = 300L
        private const val SETTLE_MS = 250L
        private val EASE = PathInterpolator(0.2f, 0f, 0f, 1f)

        /** Whether a view under `x`, `y` in `group` can scroll back up. */
        private fun scrollsUp(group: ViewGroup, x: Float, y: Float): Boolean {
            for (i in group.childCount - 1 downTo 0) {
                val child = group.getChildAt(i)
                if (child.visibility != View.VISIBLE) {
                    continue
                }
                val cx = x + group.scrollX - child.left - child.translationX
                val cy = y + group.scrollY - child.top - child.translationY
                if (cx < 0 || cy < 0 || cx >= child.width || cy >= child.height) {
                    continue
                }
                if (child.canScrollVertically(-1)) {
                    return true
                }
                if (child is ViewGroup && scrollsUp(child, cx, cy)) {
                    return true
                }
            }
            return false
        }
    }
}
