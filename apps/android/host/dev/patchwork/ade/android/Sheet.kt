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
 * away and the guest hears `dismiss`; otherwise it settles back. The guest asks it to slide away
 * with `closing`. When it grows it eases to its new height. The scrim is the view before the
 * panel in its parent, and fades as the panel goes.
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
    private var laidTop = 0f
    private var rising = false
    private var riseFrom = 0f

    init {
        panel.visibility = View.INVISIBLE
        panel.addOnLayoutChangeListener { _, _, t, _, b, _, _, _, _ ->
            if (b <= t) {
                return@addOnLayoutChangeListener
            }
            val top = layoutTop()
            if (!risen) {
                risen = true
                laidTop = top
                panel.visibility = View.VISIBLE
                rise()
                return@addOnLayoutChangeListener
            }
            val rose = laidTop - top
            laidTop = top
            if (rose <= 0f || dragging || gone) {
                return@addOnLayoutChangeListener
            }
            val left = if (rising) settle?.animatedValue as? Float ?: 0f else 0f
            if (left > MIN_LEFT) {
                riseFrom += rose / left
                place(panel.translationY + rose)
                return@addOnLayoutChangeListener
            }
            place(panel.translationY + rose)
            settleTo(0f, SETTLE_MS, EASE, false)
        }
    }

    /** Brings the panel up from below the window, keeping one pace when it grows on the way. */
    private fun rise() {
        stopSettling()
        riseFrom = hidden()
        place(riseFrom)
        val animator = ValueAnimator.ofFloat(1f, 0f)
        animator.duration = RISE_MS
        animator.interpolator = EASE
        animator.addUpdateListener { a -> place(riseFrom * (a.animatedValue as Float)) }
        animator.addListener(
            object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    rising = false
                }
            }
        )
        rising = true
        settle = animator
        animator.start()
    }

    /** Where the panel's top is laid out in the window, leaving out how far it is moved. */
    private fun layoutTop(): Float {
        val at = IntArray(2)
        panel.getLocationInWindow(at)
        return at[1] - panel.translationY
    }

    /** How far down the panel goes to be out of sight below the window. */
    private fun hidden(): Float {
        return max(panel.height.toFloat(), panel.rootView.height - layoutTop())
    }

    /** Slides the panel away, then tells the guest it is gone. */
    fun close() {
        if (gone) {
            return
        }
        gone = true
        dragging = false
        tracking = false
        if (!risen) {
            panel.post { Loom.send(id, Loom.DISMISS, null, 0f, 0f) }
            return
        }
        settleTo(hidden(), CLOSE_MS, LEAVE, true)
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
        rising = false
        settle?.let {
            it.cancel()
            settle = null
        }
    }

    private fun settleTo(target: Float, ms: Long, ease: PathInterpolator, away: Boolean) {
        stopSettling()
        val animator = ValueAnimator.ofFloat(panel.translationY, target)
        animator.duration = ms
        animator.interpolator = ease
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
                    settleTo(hidden(), SETTLE_MS, EASE, true)
                } else {
                    settleTo(0f, SETTLE_MS, EASE, false)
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
        private const val RISE_MS = 320L
        private const val SETTLE_MS = 250L
        private const val CLOSE_MS = 200L
        private const val MIN_LEFT = 0.1f
        private val EASE = PathInterpolator(0f, 0f, 0.2f, 1f)
        private val LEAVE = PathInterpolator(0.3f, 0f, 0.8f, 0.15f)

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
