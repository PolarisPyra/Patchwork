package dev.patchwork.ade.android

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.content.Context
import android.os.Build
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
import android.view.animation.DecelerateInterpolator
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.TextView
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
 *
 * Where there is no menu and the guest allows it with `swipe_back`, a swipe to the right slides
 * the screen marked `page` away instead, over the screen it goes back to, marked `peek`, and
 * the guest hears back once it is gone.
 */
class Drawer(context: Context) : FrameLayout(context) {
    private val slop: Int = ViewConfiguration.get(context).scaledTouchSlop
    private val density: Float = context.resources.displayMetrics.density
    private var layer: View? = null
    private var shown = 0f
    private var open = false
    private var settle: ValueAnimator? = null
    private var velocity: VelocityTracker? = null
    private var pointer = MotionEvent.INVALID_POINTER_ID
    private var downX = 0f
    private var downY = 0f
    private var startX = 0f
    private var startShown = 0f
    private var tracking = false
    private var dragging = false
    private var page: View? = null
    private var pageMove = Float.NaN
    private var peek: View? = null
    private var swipeBack = false
    private var backing = false
    private var predictive = false
    private var gone = 0f
    private var startGone = 0f
    private var backSettle: ValueAnimator? = null
    private val imeAnimations = mutableSetOf<WindowInsetsAnimation>()
    private var reportedVisibility: Boolean? = null
    private var animationFocus: View? = null
    /** The keyboard's height on the last frame, in px, to tell which way it is going. */
    private var lastIme = 0
    /** True once this gesture has drawn a frame where the keyboard actually moved. */
    private var sawImeProgress = false
    /** The inset height on screen when the current animation started. */
    private var imeFrom = 0
    private var imeBounded = false

    init {
        // The window draws edge to edge (Android 15 and later enforce it whatever the app asks),
        // so nothing is fitted by the framework: the app pads itself for the system bars and the
        // keyboard. Following the keyboard's own insets animation keeps the composer moving with
        // it frame by frame instead of jumping once it has settled.
        setWindowInsetsAnimationCallback(
            object : WindowInsetsAnimation.Callback(
                WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE
            ) {
                override fun onPrepare(animation: WindowInsetsAnimation) {
                    if (keyboardAnimation(animation)) {
                        if (imeAnimations.isEmpty()) {
                            animationFocus = findFocus()
                            imeBounded = false
                            sawImeProgress = false
                            // rootWindowInsets can already be the destination of a cold show.
                            // Reading that into lastIme makes the next frame look like the
                            // keyboard dropped, and the composer collapses in the middle of opening.
                            Loom.imePrepare()
                        }
                        imeAnimations.add(animation)
                    }
                }

                override fun onStart(
                    animation: WindowInsetsAnimation,
                    bounds: WindowInsetsAnimation.Bounds,
                ): WindowInsetsAnimation.Bounds {
                    if (keyboardAnimation(animation) && !imeBounded) {
                        imeFrom = lastIme
                        imeBounded = true
                    }
                    return bounds
                }

                override fun onProgress(
                    insets: WindowInsets,
                    running: MutableList<WindowInsetsAnimation>,
                ): WindowInsets {
                    val moving = running.firstOrNull(::keyboardAnimation)
                    if (moving != null) {
                        val ime = insets.getInsets(WindowInsets.Type.ime()).bottom
                        // A cold cancel reports the finished height once, fraction already 1,
                        // before the keyboard has drawn a frame. Applying it throws the composer
                        // up, and the real animation then starts from the bottom.
                        if (!sawImeProgress &&
                            moving.interpolatedFraction >= 1f &&
                            ime != lastIme &&
                            Loom.composerKeyboardPending() &&
                            ValueAnimator.areAnimatorsEnabled()
                        ) {
                            return insets
                        }
                    }
                    // Every type is present here: the keyboard part at its height this frame,
                    // the bars at theirs.
                    fit(insets)
                    if (moving != null) {
                        val ime = insets.getInsets(WindowInsets.Type.ime()).bottom
                        // No movement yet: a fraction of 1 here would finish the shape in one frame.
                        val fraction = if (imeBounded && ime == imeFrom) {
                            0f
                        } else {
                            moving.interpolatedFraction
                        }
                        if (ime != lastIme || (fraction > 0f && fraction < 1f)) {
                            sawImeProgress = true
                        }
                        if (ime != lastIme) {
                            // A drop while the open is still waiting is the cold restart, not the
                            // user dismissing. Reporting it hidden collapses the composer mid-rise.
                            if (ime > lastIme || !Loom.composerKeyboardPending()) {
                                report(ime > lastIme)
                            }
                            lastIme = ime
                        }
                        Loom.imeProgress(fraction)
                    }
                    return insets
                }

                override fun onEnd(animation: WindowInsetsAnimation) {
                    if (keyboardAnimation(animation)) {
                        imeAnimations.remove(animation)
                        if (imeAnimations.isEmpty()) {
                            val ran = sawImeProgress
                            sawImeProgress = false
                            imeBounded = false
                            // A cold input method cancels this first animation before a frame,
                            // then starts the real one. Settling here jumps to the target insets
                            // and the real animation snaps the composer back down.
                            if (!ran && Loom.composerKeyboardPending()) {
                                return
                            }
                            Loom.imeEnd()
                            rootWindowInsets?.let { settleInsets(it, animationFocus) }
                            animationFocus = null
                            Loom.composerShowFinished()
                        }
                    }
                }
            }
        )
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // Pad for the bars before the first layout. Waiting for a later inset pass lets the
        // header draw under the status bar and then drop down.
        rootWindowInsets?.let { if (imeAnimations.isEmpty()) fit(it) }
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        // During prepare Android dispatches the destination before the first progress frame.
        // Only progress owns geometry until the last overlapping IME animation finishes.
        // A cold show can also dispatch that destination with no animation running yet.
        if (imeAnimations.isEmpty()) {
            val ime = insets.getInsets(WindowInsets.Type.ime()).bottom
            if (!(ime > lastIme && Loom.composerKeyboardPending())) {
                settleInsets(insets)
            }
        }
        return WindowInsets.CONSUMED
    }

    private fun settleInsets(insets: WindowInsets, previousFocus: View? = findFocus()) {
        fit(insets)
        lastIme = insets.getInsets(WindowInsets.Type.ime()).bottom
        val visible = insets.isVisible(WindowInsets.Type.ime())
        // The composer show has been asked for, but the input method is not on screen yet.
        // Reporting it hidden, or clearing focus, would cancel the open that is still starting.
        val opening = Loom.composerKeyboardPending() && !visible
        if (!opening) report(visible)
        if (!visible && !opening && previousFocus is android.widget.EditText && previousFocus.isFocused) {
            previousFocus.clearFocus()
        }
    }

    /**
     * The composer was pressed. The guest expands it now, while a cold input method is still
     * starting, so the shape change is ready when the keyboard begins to move.
     */
    fun primeKeyboard() {
        if (reportedVisibility == true || imeAnimations.isNotEmpty()) return
        Loom.imePrepare()
        report(true)
    }

    /** Tells the guest whether the keyboard is up, once it changes. */
    private fun report(visible: Boolean) {
        if (reportedVisibility == visible) return
        reportedVisibility = visible
        Loom.send(0, Loom.KEYBOARD, null, if (visible) 1f else 0f, 0f)
    }

    /** Pads the root by the bars and cutout, and by the keyboard while it is taller.
     *  Bar insets ignore visibility, so the open animation cannot slide the header. */
    private fun fit(insets: WindowInsets) {
        val bars = insets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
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

    /**
     * Takes `view` as the shown screen, back in place when it or `move` is new. `internal` says
     * what changed inside the same screen: 1 when its content went one page deeper, -1 when it
     * came back, 0 for a whole new screen.
     */
    fun page(view: View, move: Float, internal: Int) {
        if (view === page && move == pageMove) {
            return
        }
        val sameScreen = view === page
        val arriving = !sameScreen && page != null && view !== peek && !backing
        val leaving = page
        page?.let { settled(it) }
        stopBack()
        if (backing) {
            backing = false
            dragging = false
            tracking = false
        }
        predictive = false
        quick(false)
        if (view === peek) {
            peek = null
            view.visibility = View.VISIBLE
        }
        page = view
        pageMove = move
        // The screen being left waits beneath the new one for a swipe back. Its `peek` property
        // can reach us before the new page is registered, when it still is the page and would be
        // turned away, so the leaving screen is taken here instead.
        if (arriving && leaving != null && leaving !== view) {
            peek = leaving
        }
        if (sameScreen) {
            // The screen is already in place; only its content changed. Going deeper pushes the
            // new page in over the page beneath it. Coming back settles at once: a gesture back
            // has already slid the screen out, and the swap under it is seamless.
            if (internal == 1 && peek != null) {
                pushIn(view, peek)
            } else {
                offset(0f)
            }
            return
        }
        if (arriving) {
            pushIn(view, peek)
        } else {
            offset(0f)
        }
    }

    /** Slides `view` in from the right edge while the screen beneath it slides a little left. */
    private fun pushIn(view: View, under: View?) {
        gone = 0f
        if (Loom.motionReduced) {
            under?.let {
                it.animate().cancel()
                it.translationX = beneath(0f)
            }
            view.animate().cancel()
            view.translationX = 0f
            quick(false)
            return
        }
        val w =
            if (width > 0) width.toFloat() else resources.displayMetrics.widthPixels.toFloat()
        under?.let { beneath ->
            beneath.visibility = View.VISIBLE
            beneath.translationX = 0f
            beneath.animate()
                .translationX(beneath(0f))
                .setDuration(PUSH_MS)
                .setInterpolator(PUSH)
                .start()
        }
        quick(true)
        view.translationX = w
        view.animate()
            .translationX(0f)
            .setDuration(PUSH_MS)
            .setInterpolator(PUSH)
            .withEndAction { quick(false) }
            .start()
    }

    private fun settled(view: View) {
        view.animate().cancel()
        view.alpha = 1f
    }

    /** Lets a swipe to the right take the screen `view` back, or stops it. */
    fun swipeBack(view: View, allowed: Boolean) {
        if (page == null || view === page) {
            swipeBack = allowed
        }
    }

    /** Takes `view` as the screen a swipe back uncovers, or lets it go. */
    fun peek(view: View, shown: Boolean) {
        if (shown) {
            if (view === page) {
                return
            }
            peek = view
            view.translationX = beneath(gone)
            view.visibility = if (gone > 0f) View.VISIBLE else View.INVISIBLE
        } else if (view === peek) {
            peek = null
            view.translationX = 0f
            view.visibility = View.VISIBLE
        }
    }

    /** Starts moving the screen away as the system's back gesture goes. Returns whether it did. */
    fun backStarted(): Boolean {
        if (!canSwipeBack() || dragging) {
            return false
        }
        stopBack()
        predictive = true
        quick(true)
        Loom.send(0L, Loom.SWIPE, null, 1f, 0f)
        return true
    }

    /** Moves the screen `progress` of the way out with the system's back gesture. */
    fun backProgressed(progress: Float) {
        if (predictive) {
            offset(width * max(0f, min(1f, progress)))
        }
    }

    /** Finishes the system's back gesture. Returns whether the screen was moving with it. */
    fun backInvoked(): Boolean {
        if (!predictive) {
            return false
        }
        predictive = false
        backTo(true)
        return true
    }

    /** Puts the screen back in place when the system's back gesture is given up. */
    fun backCancelled() {
        if (predictive) {
            predictive = false
            backTo(false)
        }
    }

    private fun canSwipeBack(): Boolean {
        return swipeBack && page != null && layer == null
    }

    private fun beneath(x: Float): Float {
        return -PARALLAX * max(0f, width - x)
    }

    private fun offset(x: Float) {
        gone = x
        page?.translationX = x
        val under = peek ?: return
        under.translationX = beneath(x)
        val visibility = if (x > 0f) View.VISIBLE else View.INVISIBLE
        if (under.visibility != visibility) {
            under.visibility = visibility
        }
    }

    override fun onDetachedFromWindow() {
        imeAnimations.clear()
        reportedVisibility = null
        animationFocus = null
        lastIme = 0
        sawImeProgress = false
        imeBounded = false
        Loom.imeEnd()
        stopSettling()
        stopBack()
        velocity?.recycle()
        velocity = null
        quick(false)
        super.onDetachedFromWindow()
    }

    private fun quick(on: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            return
        }
        val rate =
            if (on) View.REQUESTED_FRAME_RATE_CATEGORY_HIGH else View.REQUESTED_FRAME_RATE_CATEGORY_DEFAULT
        setRequestedFrameRate(rate)
        page?.setRequestedFrameRate(rate)
        peek?.setRequestedFrameRate(rate)
    }

    private fun stopBack() {
        backSettle?.let {
            it.cancel()
            backSettle = null
        }
    }

    private fun backTo(leave: Boolean) {
        stopBack()
        val w = width.toFloat()
        val target = if (leave) w else 0f
        if (Loom.motionReduced) {
            offset(target)
            quick(false)
            if (leave) {
                Loom.send(0L, Loom.BACK, null, 0f, 0f)
            } else {
                Loom.send(0L, Loom.SWIPE, null, 0f, 0f)
            }
            return
        }
        val animator = ValueAnimator.ofFloat(gone, target)
        animator.duration = if (w > 0) (SETTLE_MS * abs(target - gone) / w).toLong() else 0L
        animator.interpolator = DecelerateInterpolator(1.5f)
        animator.addUpdateListener { a -> offset(a.animatedValue as Float) }
        animator.addListener(
            object : AnimatorListenerAdapter() {
                private var stopped = false

                override fun onAnimationCancel(animation: Animator) {
                    stopped = true
                }

                override fun onAnimationEnd(animation: Animator) {
                    if (stopped) {
                        return
                    }
                    backSettle = null
                    quick(false)
                    if (leave) {
                        Loom.send(0L, Loom.BACK, null, 0f, 0f)
                    } else {
                        Loom.send(0L, Loom.SWIPE, null, 0f, 0f)
                    }
                }
            }
        )
        backSettle = animator
        animator.start()
    }

    /** Forgets `view` when it was the menu's layer or a screen it moves. */
    fun drop(view: View?) {
        if (view === page) {
            stopBack()
            page = null
            pageMove = Float.NaN
            backing = false
            predictive = false
            gone = 0f
        }
        if (view === peek) {
            peek = null
        }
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
        page?.importantForAccessibility = if (share > 0f) {
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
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
        if (Loom.motionReduced) {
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
            return layer != null || canSwipeBack()
        }
        return taken || tracking
    }

    private fun track(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            pointer = event.getPointerId(0)
        }
        val index = event.findPointerIndex(pointer)
        if (index < 0) {
            return dragging
        }
        val x = event.getX(index)
        val y = event.getY(index)
        when (event.actionMasked) {
            MotionEvent.ACTION_POINTER_UP -> {
                velocity?.addMovement(event)
                if (event.getPointerId(event.actionIndex) != pointer) {
                    return dragging
                }
                val next = if (event.actionIndex == 0) 1 else 0
                pointer = event.getPointerId(next)
                val nextX = event.getX(next)
                downX = nextX
                downY = event.getY(next)
                startX = nextX
                startShown = shown
                startGone = gone
                return dragging
            }
            MotionEvent.ACTION_DOWN -> {
                velocity?.recycle()
                val tracker = VelocityTracker.obtain()
                velocity = tracker
                tracker.addMovement(event)
                downX = x
                downY = y
                tracking = (layer != null || canSwipeBack()) && !predictive
                dragging = false
                backing = false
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
                if (backing) {
                    offset(max(0f, min(width.toFloat(), startGone + x - startX)))
                    return true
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
                if (backing) {
                    var leave = false
                    if (event.actionMasked == MotionEvent.ACTION_UP) {
                        val speed = speed(event)
                        leave = speed > FLING_DP || (speed >= -FLING_DP && gone > width * 0.5f)
                    }
                    backing = false
                    dragging = false
                    tracking = false
                    backTo(leave)
                    return true
                }
                var target = open
                if (event.actionMasked == MotionEvent.ACTION_UP) {
                    val speed = speed(event)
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
        if (layer == null) {
            return beginBack(x, opening)
        }
        if (opening == open || (opening && (scrollsTowardStart(this, downX, downY, false) || hasSelectedText()))) {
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

    private fun beginBack(x: Float, opening: Boolean): Boolean {
        if (!opening || !canSwipeBack() || scrollsTowardStart(this, downX, downY, false) || hasSelectedText()) {
            tracking = false
            return false
        }
        stopBack()
        page?.let { settled(it) }
        quick(true)
        dragging = true
        backing = true
        startX = x
        startGone = gone
        parent?.requestDisallowInterceptTouchEvent(true)
        Loom.call("keyboard_hide", "")
        Loom.send(0L, Loom.SWIPE, null, 1f, 0f)
        return true
    }

    private fun hasSelectedText(): Boolean = (findFocus() as? TextView)?.hasSelection() == true

    private fun speed(event: MotionEvent): Float {
        val tracker = velocity ?: return 0f
        tracker.addMovement(event)
        tracker.computeCurrentVelocity(1000)
        return tracker.getXVelocity(pointer) / density
    }

    private companion object {
        private const val PARALLAX = 0.3f
        private const val FLING_DP = 600f
        private const val SETTLE_MS = 240L
        private const val SIDEWAYS = 1.5f
        private const val PUSH_MS = 280L
        private val PUSH = PathInterpolator(0.05f, 0.7f, 0.1f, 1f)

        private fun keyboardAnimation(animation: WindowInsetsAnimation): Boolean {
            return (animation.typeMask and WindowInsets.Type.ime()) != 0
        }
    }
}

/** Whether a view under `x`, `y` in `group` can scroll back to its start along `vertical`. */
internal fun scrollsTowardStart(group: ViewGroup, x: Float, y: Float, vertical: Boolean): Boolean {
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
        if (if (vertical) child.canScrollVertically(-1) else child.canScrollHorizontally(-1)) {
            return true
        }
        if (child is ViewGroup && scrollsTowardStart(child, cx, cy, vertical)) {
            return true
        }
    }
    return false
}
