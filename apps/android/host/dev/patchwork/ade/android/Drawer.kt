package dev.patchwork.ade.android

import android.animation.ValueAnimator
import android.content.Context
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * The app's screen, which brings the app's menu out with a swipe to the right and puts it away
 * with a swipe to the left. The menu follows the finger and settles open or shut when it lets
 * go, and the guest hears which.
 *
 * The menu's layer is the view the guest marks with a `drawer` property: a scrim first, then
 * a row whose first child is the menu itself.
 */
class Drawer(context: Context) : FrameLayout(context) {
    private val slop: Int = ViewConfiguration.get(context).scaledTouchSlop
    private val density: Float = context.resources.displayMetrics.density
    private var layer: View? = null
    private var shown = 0f
    private var open = false
    private var settle: ValueAnimator? = null
    private var velocity: VelocityTracker? = null
    private var downX = 0f
    private var downY = 0f
    private var startX = 0f
    private var startShown = 0f
    private var tracking = false
    private var dragging = false
    private var typing = false
    private var sliding = 0

    init {
        viewTreeObserver.addOnGlobalLayoutListener { keyboardMoved() }
        setWindowInsetsAnimationCallback(
            object : WindowInsetsAnimation.Callback(
                WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE
            ) {
                override fun onPrepare(animation: WindowInsetsAnimation) {
                    if (keyboardAnimation(animation)) {
                        sliding++
                    }
                }

                override fun onStart(
                    animation: WindowInsetsAnimation,
                    bounds: WindowInsetsAnimation.Bounds,
                ): WindowInsetsAnimation.Bounds {
                    if (keyboardAnimation(animation)) {
                        keyboardMoved()
                    }
                    return bounds
                }

                override fun onProgress(
                    insets: WindowInsets,
                    running: MutableList<WindowInsetsAnimation>,
                ): WindowInsets {
                    fit(insets)
                    return insets
                }

                override fun onEnd(animation: WindowInsetsAnimation) {
                    if (keyboardAnimation(animation)) {
                        sliding = max(0, sliding - 1)
                        val now = rootWindowInsets
                        if (now != null) {
                            fit(now)
                        }
                    }
                }
            }
        )
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        if (sliding == 0) {
            fit(insets)
        }
        return WindowInsets.CONSUMED
    }

    private fun fit(insets: WindowInsets) {
        val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        val keyboard = insets.getInsets(WindowInsets.Type.ime())
        val bottom = max(bars.bottom, keyboard.bottom)
        if (paddingLeft != bars.left ||
            paddingTop != bars.top ||
            paddingRight != bars.right ||
            paddingBottom != bottom
        ) {
            setPadding(bars.left, bars.top, bars.right, bottom)
        }
    }

    private fun keyboardMoved() {
        val insets = rootWindowInsets ?: return
        val up = insets.isVisible(WindowInsets.Type.ime())
        if (typing && !up) {
            val focused = findFocus()
            focused?.clearFocus()
        }
        typing = up
    }

    /** Takes `view` as the menu's layer, which the guest wants open or shut. */
    fun layer(view: View, wantOpen: Boolean) {
        if (view !== layer) {
            stopSettling()
            layer = view
            open = wantOpen
            shown = if (wantOpen) 1f else 0f
            view.addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ ->
                if (v === layer) {
                    show(shown)
                }
            }
            show(shown)
            return
        }
        if (wantOpen != open && !dragging) {
            open = wantOpen
            settleTo(if (wantOpen) 1f else 0f)
        }
    }

    /** Forgets `view` when it was the menu's layer. */
    fun drop(view: View?) {
        if (view === layer) {
            stopSettling()
            layer = null
            dragging = false
            tracking = false
        }
    }

    private fun slide(): View? {
        val layer = layer
        if (layer !is ViewGroup || layer.childCount < 2) {
            return null
        }
        return layer.getChildAt(1)
    }

    private fun reach(): Float {
        val slide = slide()
        if (slide is ViewGroup && slide.childCount > 0) {
            return slide.getChildAt(0).width.toFloat()
        }
        return if (slide == null) 0f else slide.width.toFloat()
    }

    private fun show(share: Float) {
        shown = share
        val layer = layer ?: return
        layer.visibility = if (share <= 0f) View.INVISIBLE else View.VISIBLE
        val slide = slide() ?: return
        slide.translationX = -reach() * (1f - share)
        (layer as ViewGroup).getChildAt(0).alpha = share
    }

    private fun stopSettling() {
        settle?.let {
            it.cancel()
            settle = null
        }
    }

    private fun settleTo(target: Float) {
        stopSettling()
        val from = shown
        if (from == target) {
            show(target)
            return
        }
        val animator = ValueAnimator.ofFloat(from, target)
        animator.duration = (SETTLE_MS * abs(target - from)).toLong()
        animator.interpolator = DecelerateInterpolator()
        animator.addUpdateListener { a -> show(a.animatedValue as Float) }
        settle = animator
        animator.start()
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        return track(event)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val taken = track(event)
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            return layer != null
        }
        return taken || tracking
    }

    private fun track(event: MotionEvent): Boolean {
        val x = event.x
        val y = event.y
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                velocity?.recycle()
                val tracker = VelocityTracker.obtain()
                velocity = tracker
                tracker.addMovement(event)
                downX = x
                downY = y
                tracking = layer != null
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
                val reach = reach()
                if (reach > 0) {
                    show(max(0f, min(1f, startShown + (x - startX) / reach)))
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (!dragging) {
                    tracking = false
                    return false
                }
                var target = open
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    var speed = 0f
                    val tracker = velocity
                    if (tracker != null) {
                        tracker.addMovement(event)
                        tracker.computeCurrentVelocity(1000)
                        speed = tracker.xVelocity / density
                    }
                    target = speed > FLING_DP || (speed >= -FLING_DP && shown > 0.5f)
                }
                dragging = false
                tracking = false
                settleTo(if (target) 1f else 0f)
                if (target != open) {
                    open = target
                    Loom.send(0L, Loom.DRAWER, null, if (target) 1f else 0f, 0f)
                }
                return true
            }
            else -> return false
        }
    }

    /** Whether the finger, now at `x`, `y`, has started a swipe that moves the menu. */
    private fun begin(x: Float, y: Float): Boolean {
        val dx = x - downX
        val dy = y - downY
        if (abs(dy) > slop && abs(dy) * SIDEWAYS > abs(dx)) {
            tracking = false
            return false
        }
        if (abs(dx) <= slop || abs(dx) < abs(dy) * SIDEWAYS) {
            return false
        }
        val opening = dx > 0
        if (opening == open || (opening && scrollsBack(this, downX, downY))) {
            tracking = false
            return false
        }
        stopSettling()
        dragging = true
        startX = x
        startShown = shown
        parent?.requestDisallowInterceptTouchEvent(true)
        if (opening) {
            Loom.call("keyboard_hide", "")
        }
        return true
    }

    private companion object {
        private const val FLING_DP = 600f
        private const val SETTLE_MS = 240L
        private const val SIDEWAYS = 1.5f

        private fun keyboardAnimation(animation: WindowInsetsAnimation): Boolean {
            return (animation.typeMask and WindowInsets.Type.ime()) != 0
        }

        /** Whether a view under `x`, `y` in `group` can scroll back to its start sideways. */
        private fun scrollsBack(group: ViewGroup, x: Float, y: Float): Boolean {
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
                if (child.canScrollHorizontally(-1)) {
                    return true
                }
                if (child is ViewGroup && scrollsBack(child, cx, cy)) {
                    return true
                }
            }
            return false
        }
    }
}
