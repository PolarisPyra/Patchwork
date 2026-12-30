package dev.patchwork.ade.android

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.content.Context
import android.view.MotionEvent
import android.view.View
import android.view.View.MeasureSpec
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.animation.LinearInterpolator
import android.view.animation.PathInterpolator
import android.widget.EditText
import java.lang.ref.WeakReference

/**
 * A container that lays its children along one axis, as Loom's stacks do: a gap between them,
 * spare room shared by their grow weights, and each placed across the axis by its alignment.
 * The depth axis piles them on top of each other instead. A child marked absolute is placed by
 * its edges and takes no room.
 */
class Flex(context: Context) : ViewGroup(context) {
    @JvmField var axis = VERTICAL
    @JvmField var gap = 0
    @JvmField var align = STRETCH
    @JvmField var justify = START

    private var morphing: ValueAnimator? = null
    private var morphFrom = 0
    private var morphShare = 1f
    private var morphNatural = 0
    private var morphWasClipped = false
    private var morphWaitingForKeyboard = false
    private var morphDrivenByKeyboard = false
    private var morphFallback: Runnable? = null
    private var morphDurationMs = 0L
    @JvmField var sheet: Sheet? = null
    @JvmField var rows: Rows? = null

    init {
        clipToPadding = false
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
        val sheet = sheet
        return sheet != null && sheet.intercept(event)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        val sheet = sheet
        if (sheet != null) {
            return sheet.touch(event)
        }
        return super.onTouchEvent(event)
    }

    /**
     * Springs this container from the height it has now to the height its next layout gives it,
     * over `ms` milliseconds, as the Claude app's composer does: a critically damped spring of
     * stiffness 400, held to its bottom edge so it opens upward. A field among its children
     * waits a moment, then fades in at its new place; the rest stays as it is. With animations
     * off (Remove animations), it takes its new height at once.
     */
    fun morph(ms: Long) {
        if (height == 0 || !ValueAnimator.areAnimatorsEnabled()) {
            return
        }
        if (!isMorphActive()) {
            morphWasClipped = clipToOutline
        }
        cancelMorph()
        morphFrom = height
        morphShare = 0f
        morphDurationMs = ms
        clipToOutline = true
        fadeFields(0f)

        if (keyboardAnimating) {
            morphDrivenByKeyboard = true
            activeKeyboardMorph = WeakReference(this)
            requestLayout()
            return
        }

        val imeVisible = rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true
        if (hasFocus() && !imeVisible) {
            morphWaitingForKeyboard = true
            activeKeyboardMorph = WeakReference(this)
            val fallback = Runnable {
                if (!morphWaitingForKeyboard) {
                    return@Runnable
                }
                morphWaitingForKeyboard = false
                clearKeyboardMorphRef()
                startMorphSpring(morphDurationMs)
            }
            morphFallback = fallback
            postDelayed(fallback, IME_WAIT_MS)
            requestLayout()
            return
        }

        startMorphSpring(ms)
    }

    private fun isMorphActive(): Boolean {
        return morphing != null || morphWaitingForKeyboard || morphDrivenByKeyboard
    }

    private fun clearKeyboardMorphRef() {
        if (activeKeyboardMorph?.get() === this) {
            activeKeyboardMorph = null
        }
    }

    private fun cancelMorph() {
        morphing?.cancel()
        morphing = null
        morphFallback?.let { removeCallbacks(it) }
        morphFallback = null
        morphWaitingForKeyboard = false
        morphDrivenByKeyboard = false
        clearKeyboardMorphRef()
    }

    private fun finishMorph() {
        morphing = null
        morphFallback?.let { removeCallbacks(it) }
        morphFallback = null
        morphWaitingForKeyboard = false
        morphDrivenByKeyboard = false
        clearKeyboardMorphRef()
        morphShare = 1f
        fadeFields(1f)
        clipToOutline = morphWasClipped
        requestLayout()
    }

    private fun startMorphSpring(ms: Long) {
        val animator = ValueAnimator.ofFloat(0f, 1f)
        animator.duration = ms
        animator.interpolator = LinearInterpolator()
        val tail = spring(SPRING * ms / 1000f)
        animator.addUpdateListener { a ->
            val time = a.animatedFraction
            val wt = SPRING * time * ms / 1000f
            morphShare = 1f - Math.max(0f, Math.min(1f, (spring(wt) - tail) / (1f - tail)))
            val wait = Math.max(0f, Math.min(1f, (time - FADE_WAIT) / (1f - FADE_WAIT)))
            fadeFields(FADE.getInterpolation(wait))
            requestLayout()
        }
        animator.addListener(
            object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(a: Animator) {
                    if (morphing !== a) {
                        return
                    }
                    finishMorph()
                }
            }
        )
        morphing = animator
        animator.start()
    }

    override fun onDetachedFromWindow() {
        if (isMorphActive()) {
            cancelMorph()
            morphShare = 1f
            fadeFields(1f)
            clipToOutline = morphWasClipped
        }
        super.onDetachedFromWindow()
    }

    private fun fadeFields(alpha: Float) {
        for (i in 0 until childCount) {
            val child = getChildAt(i)
            if (child is EditText) {
                child.alpha = alpha
            }
        }
    }

    /** How one child sits in its container. Sizes are pixels. */
    class LP : ViewGroup.LayoutParams(WRAP, WRAP) {
        @JvmField var grow = 0f
        @JvmField var shrink = 0f
        @JvmField var alignSelf = UNSET
        @JvmField var absolute = false
        @JvmField var top = NONE
        @JvmField var left = NONE
        @JvmField var right = NONE
        @JvmField var bottom = NONE
        @JvmField var minWidth = 0
        @JvmField var minHeight = 0
        @JvmField var maxWidth = Int.MAX_VALUE
        @JvmField var maxHeight = Int.MAX_VALUE

        companion object {
            const val FILL = -1
            const val WRAP = -2
            const val NONE = Int.MIN_VALUE
        }
    }

    override fun generateDefaultLayoutParams(): ViewGroup.LayoutParams {
        return LP()
    }

    override fun checkLayoutParams(p: ViewGroup.LayoutParams?): Boolean {
        return p is LP
    }

    override fun generateLayoutParams(p: ViewGroup.LayoutParams?): ViewGroup.LayoutParams {
        return LP()
    }

    private fun alignOf(p: LP): Int {
        return if (p.alignSelf == UNSET) align else p.alignSelf
    }

    private fun crossSpecOf(
        p: LP,
        vertical: Boolean,
        crossMode: Int,
        availCross: Int,
        crossBounded: Boolean,
    ): Int {
        val crossWant = if (vertical) p.width else p.height
        val crossMax = if (vertical) p.maxWidth else p.maxHeight
        return if (crossMode == MeasureSpec.EXACTLY && alignOf(p) == STRETCH && crossWant < 0) {
            exact(Math.min(availCross, crossMax))
        } else {
            spec(crossWant, availCross, crossBounded, crossMax)
        }
    }

    private fun measureOne(child: View, p: LP, wSpec: Int, hSpec: Int) {
        child.measure(wSpec, hSpec)
        val w = clamp(child.measuredWidth, p.minWidth, p.maxWidth)
        val h = clamp(child.measuredHeight, p.minHeight, p.maxHeight)
        if (w != child.measuredWidth || h != child.measuredHeight) {
            child.measure(exact(w), exact(h))
        }
    }

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val padW = paddingLeft + paddingRight
        val padH = paddingTop + paddingBottom
        val wBounded = MeasureSpec.getMode(widthSpec) != MeasureSpec.UNSPECIFIED
        val hBounded = MeasureSpec.getMode(heightSpec) != MeasureSpec.UNSPECIFIED
        val availW = Math.max(0, MeasureSpec.getSize(widthSpec) - padW)
        val availH = Math.max(0, MeasureSpec.getSize(heightSpec) - padH)
        var contentW = 0
        var contentH = 0
        val count = childCount

        if (axis == DEPTH) {
            for (i in 0 until count) {
                val child = getChildAt(i)
                val p = lp(child)
                if (child.visibility == View.GONE || p.absolute) {
                    continue
                }
                val w = if (p.width == LP.WRAP && alignOf(p) == STRETCH) LP.FILL else p.width
                val h = if (p.height == LP.WRAP && justify == STRETCH) LP.FILL else p.height
                measureOne(
                    child,
                    p,
                    spec(w, availW, wBounded, p.maxWidth),
                    spec(h, availH, hBounded, p.maxHeight),
                )
                contentW = Math.max(contentW, child.measuredWidth)
                contentH = Math.max(contentH, child.measuredHeight)
            }
        } else {
            val vertical = axis == VERTICAL
            val mainBounded = if (vertical) hBounded else wBounded
            val crossBounded = if (vertical) wBounded else hBounded
            val crossMode = MeasureSpec.getMode(if (vertical) widthSpec else heightSpec)
            val availMain = if (vertical) availH else availW
            val availCross = if (vertical) availW else availH
            var used = 0
            var shown = 0
            var weights = 0f
            var shrinkCount = 0
            for (i in 0 until count) {
                val child = getChildAt(i)
                val p = lp(child)
                if (child.visibility == View.GONE || p.absolute) {
                    continue
                }
                shown++
                val mainWant = if (vertical) p.height else p.width
                if ((p.grow > 0 || mainWant == LP.FILL) && mainBounded) {
                    weights += if (p.grow > 0) p.grow else 1f
                    continue
                }
                if (p.shrink > 0 && mainBounded) {
                    shrinkCount++
                    continue
                }
                val mainMax = if (vertical) p.maxHeight else p.maxWidth
                val mainSpec =
                    spec(
                        if (mainWant == LP.FILL) LP.WRAP else mainWant,
                        availMain - used,
                        mainBounded,
                        mainMax,
                    )
                val crossSpec = crossSpecOf(p, vertical, crossMode, availCross, crossBounded)
                if (vertical) {
                    measureOne(child, p, crossSpec, mainSpec)
                    used += child.measuredHeight
                } else {
                    measureOne(child, p, mainSpec, crossSpec)
                    used += child.measuredWidth
                }
            }
            used += if (shown > 1) gap * (shown - 1) else 0
            if (shrinkCount > 0) {
                val availShrink = Math.max(0, availMain - used)
                var shrinkUsed = 0
                var shrinkWeights = 0f
                for (i in 0 until count) {
                    val child = getChildAt(i)
                    val p = lp(child)
                    val mainWant = if (vertical) p.height else p.width
                    if (child.visibility == View.GONE ||
                        p.absolute ||
                        p.grow > 0 ||
                        mainWant == LP.FILL ||
                        p.shrink <= 0f
                    ) {
                        continue
                    }
                    val mainMax = if (vertical) p.maxHeight else p.maxWidth
                    val mainSpec = spec(mainWant, availShrink, true, mainMax)
                    val crossSpec = crossSpecOf(p, vertical, crossMode, availCross, crossBounded)
                    if (vertical) {
                        measureOne(child, p, crossSpec, mainSpec)
                        shrinkUsed += child.measuredHeight
                    } else {
                        measureOne(child, p, mainSpec, crossSpec)
                        shrinkUsed += child.measuredWidth
                    }
                    shrinkWeights += p.shrink
                }
                if (shrinkUsed > availShrink && shrinkWeights > 0f) {
                    var overflow = shrinkUsed - availShrink
                    var remWeights = shrinkWeights
                    shrinkUsed = 0
                    for (i in 0 until count) {
                        val child = getChildAt(i)
                        val p = lp(child)
                        val mainWant = if (vertical) p.height else p.width
                        if (child.visibility == View.GONE ||
                            p.absolute ||
                            p.grow > 0 ||
                            mainWant == LP.FILL ||
                            p.shrink <= 0f
                        ) {
                            continue
                        }
                        val cur = if (vertical) child.measuredHeight else child.measuredWidth
                        val minMain = if (vertical) p.minHeight else p.minWidth
                        val cut = Math.round(overflow * p.shrink / remWeights)
                        val target = Math.max(minMain, cur - cut)
                        val actualCut = Math.max(0, cur - target)
                        overflow = Math.max(0, overflow - actualCut)
                        remWeights -= p.shrink
                        if (target != cur) {
                            val crossSpec = crossSpecOf(p, vertical, crossMode, availCross, crossBounded)
                            if (vertical) {
                                measureOne(child, p, crossSpec, exact(target))
                            } else {
                                measureOne(child, p, exact(target), crossSpec)
                            }
                        }
                        shrinkUsed += if (vertical) child.measuredHeight else child.measuredWidth
                    }
                }
                used += shrinkUsed
            }
            var spare = Math.max(0, availMain - used)
            for (i in 0 until count) {
                if (weights <= 0f) {
                    break
                }
                val child = getChildAt(i)
                val p = lp(child)
                val mainWant = if (vertical) p.height else p.width
                if (child.visibility == View.GONE ||
                    p.absolute ||
                    !(p.grow > 0 || mainWant == LP.FILL)
                ) {
                    continue
                }
                val weight = if (p.grow > 0) p.grow else 1f
                val share = Math.round(spare * weight / weights)
                spare -= share
                weights -= weight
                val crossSpec = crossSpecOf(p, vertical, crossMode, availCross, crossBounded)
                if (vertical) {
                    measureOne(child, p, crossSpec, exact(share))
                    used += child.measuredHeight
                } else {
                    measureOne(child, p, exact(share), crossSpec)
                    used += child.measuredWidth
                }
            }
            var cross = 0
            for (i in 0 until count) {
                val child = getChildAt(i)
                if (child.visibility == View.GONE || lp(child).absolute) {
                    continue
                }
                cross = Math.max(cross, if (vertical) child.measuredWidth else child.measuredHeight)
            }
            val crossSize = if (crossMode == MeasureSpec.EXACTLY) availCross else cross
            for (i in 0 until count) {
                val child = getChildAt(i)
                val p = lp(child)
                if (child.visibility == View.GONE || p.absolute || alignOf(p) != STRETCH) {
                    continue
                }
                val crossWant = if (vertical) p.width else p.height
                if (crossWant >= 0) {
                    continue
                }
                val have = if (vertical) child.measuredWidth else child.measuredHeight
                val target = Math.min(crossSize, if (vertical) p.maxWidth else p.maxHeight)
                if (have == target) {
                    continue
                }
                if (vertical) {
                    measureOne(child, p, exact(target), exact(child.measuredHeight))
                } else {
                    measureOne(child, p, exact(child.measuredWidth), exact(target))
                }
                cross = Math.max(cross, target)
            }
            contentW = if (vertical) cross else used
            contentH = if (vertical) used else cross
        }

        val width = View.resolveSize(Math.max(contentW + padW, suggestedMinimumWidth), widthSpec)
        var height = View.resolveSize(Math.max(contentH + padH, suggestedMinimumHeight), heightSpec)
        morphNatural = height
        if (morphShare < 1f) {
            height = Math.round(morphFrom + (height - morphFrom) * morphShare)
        }
        setMeasuredDimension(width, height)

        for (i in 0 until count) {
            val child = getChildAt(i)
            val p = lp(child)
            if (child.visibility == View.GONE || !p.absolute) {
                continue
            }
            val w =
                if (p.left != LP.NONE && p.right != LP.NONE) {
                    exact(width - p.left - p.right)
                } else {
                    spec(p.width, width, true, p.maxWidth)
                }
            val h =
                if (p.top != LP.NONE && p.bottom != LP.NONE) {
                    exact(height - p.top - p.bottom)
                } else {
                    spec(p.height, height, true, p.maxHeight)
                }
            measureOne(child, p, w, h)
        }
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        arrange(l, t, r, b)
        rows?.settle(this)
    }

    private fun arrange(l: Int, t: Int, r: Int, b: Int) {
        val width = r - l
        val height = if (morphShare < 1f) morphNatural else b - t
        val left = paddingLeft
        val top = paddingTop + (b - t) - height
        val innerW = width - left - paddingRight
        val innerH = height - top - paddingBottom
        val count = childCount

        for (i in 0 until count) {
            val child = getChildAt(i)
            val p = lp(child)
            if (child.visibility == View.GONE || !p.absolute) {
                continue
            }
            val cw = child.measuredWidth
            val ch = child.measuredHeight
            val x =
                if (p.left != LP.NONE) {
                    p.left
                } else if (p.right != LP.NONE) {
                    width - p.right - cw
                } else {
                    0
                }
            val y =
                if (p.top != LP.NONE) {
                    p.top
                } else if (p.bottom != LP.NONE) {
                    height - p.bottom - ch
                } else {
                    0
                }
            child.layout(x, y, x + cw, y + ch)
        }

        if (axis == DEPTH) {
            for (i in 0 until count) {
                val child = getChildAt(i)
                val p = lp(child)
                if (child.visibility == View.GONE || p.absolute) {
                    continue
                }
                val cw = child.measuredWidth
                val ch = child.measuredHeight
                val x = left + offset(alignOf(p), innerW - cw)
                val y = top + offset(justify, innerH - ch)
                child.layout(x, y, x + cw, y + ch)
            }
            return
        }

        val vertical = axis == VERTICAL
        var used = 0
        var shown = 0
        for (i in 0 until count) {
            val child = getChildAt(i)
            if (child.visibility == View.GONE || lp(child).absolute) {
                continue
            }
            shown++
            used += if (vertical) child.measuredHeight else child.measuredWidth
        }
        val inner = if (vertical) innerH else innerW
        val free = inner - used - (if (shown > 1) gap * (shown - 1) else 0)
        var pos = 0
        var between = gap
        if (justify == CENTER) {
            pos = free / 2
        } else if (justify == END) {
            pos = free
        } else if (justify == BETWEEN && shown > 1) {
            between = gap + Math.max(0, free) / (shown - 1)
        }
        for (i in 0 until count) {
            val child = getChildAt(i)
            val p = lp(child)
            if (child.visibility == View.GONE || p.absolute) {
                continue
            }
            val cw = child.measuredWidth
            val ch = child.measuredHeight
            if (vertical) {
                val x = left + offset(alignOf(p), innerW - cw)
                val y = top + pos
                child.layout(x, y, x + cw, y + ch)
                pos += ch + between
            } else {
                val x = left + pos
                val y = top + offset(alignOf(p), innerH - ch)
                child.layout(x, y, x + cw, y + ch)
                pos += cw + between
            }
        }
    }

    companion object {
        const val VERTICAL = 0
        const val HORIZONTAL = 1
        const val DEPTH = 2

        const val START = 0
        const val CENTER = 1
        const val END = 2
        const val STRETCH = 3
        const val BETWEEN = 4
        const val UNSET = -1

        private const val SPRING = 20f
        private const val FADE_WAIT = 0.2f
        private const val IME_WAIT_MS = 140L
        private val FADE = PathInterpolator(0.2f, 0f, 0f, 1f)
        private var keyboardAnimating = false
        private var activeKeyboardMorph: WeakReference<Flex>? = null

        fun onKeyboardPrepare() {
            keyboardAnimating = true
        }

        fun onKeyboardStart() {
            keyboardAnimating = true
            val view = activeKeyboardMorph?.get() ?: return
            if (view.morphWaitingForKeyboard) {
                view.morphFallback?.let { view.removeCallbacks(it) }
                view.morphFallback = null
                view.morphWaitingForKeyboard = false
                view.morphDrivenByKeyboard = true
            }
        }

        fun onKeyboardProgress(fraction: Float) {
            val view = activeKeyboardMorph?.get() ?: return
            if (!view.morphDrivenByKeyboard) {
                return
            }
            val clamped = Math.max(0f, Math.min(1f, fraction))
            view.morphShare = clamped
            val wait = Math.max(0f, Math.min(1f, (clamped - FADE_WAIT) / (1f - FADE_WAIT)))
            view.fadeFields(FADE.getInterpolation(wait))
            view.requestLayout()
        }

        fun onKeyboardEnd() {
            keyboardAnimating = false
            val view = activeKeyboardMorph?.get()
            activeKeyboardMorph = null
            if (view != null && (view.morphDrivenByKeyboard || view.morphWaitingForKeyboard)) {
                view.finishMorph()
            }
        }

        private fun spring(wt: Float): Float {
            return (1f + wt) * Math.exp(-wt.toDouble()).toFloat()
        }

        private fun lp(child: View): LP {
            val p = child.layoutParams
            return if (p is LP) p else LP()
        }

        private fun clamp(size: Int, min: Int, max: Int): Int {
            return Math.max(min, Math.min(max, size))
        }

        private fun spec(want: Int, avail: Int, bounded: Boolean, max: Int): Int {
            if (want >= 0) {
                return MeasureSpec.makeMeasureSpec(Math.min(want, max), MeasureSpec.EXACTLY)
            }
            if (!bounded) {
                return if (max == Int.MAX_VALUE) {
                    MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                } else {
                    MeasureSpec.makeMeasureSpec(max, MeasureSpec.AT_MOST)
                }
            }
            val room = Math.max(0, Math.min(avail, max))
            return MeasureSpec.makeMeasureSpec(
                room,
                if (want == LP.FILL) MeasureSpec.EXACTLY else MeasureSpec.AT_MOST,
            )
        }

        private fun exact(size: Int): Int {
            return MeasureSpec.makeMeasureSpec(Math.max(0, size), MeasureSpec.EXACTLY)
        }

        private fun offset(align: Int, free: Int): Int {
            if (align == CENTER) {
                return free / 2
            }
            if (align == END) {
                return free
            }
            return 0
        }
    }
}
