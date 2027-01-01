package dev.patchwork.ade.android

import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import java.util.WeakHashMap

class Rows(private val mostArrived: Int) {
    private val tops = WeakHashMap<View, Int>()
    private var shown = false
    private var lastCount = -1

    /**
     * Records where the children are now and, when [animate], moves the ones that shifted with a
     * short slide and lets new ones rise in. A slide is only meaningful when rows were removed and
     * the rest collapse into the gap; while content grows (a streaming reply) tops change on every
     * layout, and sliding there reads as a bounce, so those positions are recorded and the rows
     * move with the layout instead. While a box is following the keyboard nothing animates at all:
     * the rows must move with the layout, not beside it.
     */
    fun settle(parent: ViewGroup, animate: Boolean = true) {
        val animateRows = animate && !Loom.motionReduced
        val density = parent.resources.displayMetrics.density
        val arrived = ArrayList<View>()
        val shrunk = lastCount >= 0 && parent.childCount < lastCount
        lastCount = parent.childCount
        for (i in 0 until parent.childCount) {
            val child = parent.getChildAt(i)
            if (child.visibility == View.GONE) {
                continue
            }
            val was = tops.put(child, child.top)
            if (!shown || !animateRows) {
                continue
            }
            if (was == null) {
                arrived.add(child)
            } else if (shrunk && was != child.top) {
                child.translationY += (was - child.top).toFloat()
                child.animate().translationY(0f).setDuration(MOVE_MS).setInterpolator(EASE).start()
            }
        }
        if (animateRows && arrived.size in 1..mostArrived) {
            for (child in arrived) {
                child.alpha = 0f
                child.translationY = RISE_DP * density
                child.animate()
                    .alpha(1f)
                    .translationY(0f)
                    .setDuration(MOVE_MS)
                    .setInterpolator(EASE)
                    .start()
            }
        }
        shown = shown || parent.childCount > 0
    }

    fun shift(parent: ViewGroup, by: Int) {
        for (i in 0 until parent.childCount) {
            val child = parent.getChildAt(i)
            if (child.visibility == View.GONE) {
                continue
            }
            if (Loom.motionReduced) {
                child.animate().cancel()
                child.translationY = 0f
                continue
            }
            child.translationY += by.toFloat()
            child.animate().translationY(0f).setDuration(MOVE_MS).setInterpolator(EASE).start()
        }
    }

    private companion object {
        private const val MOVE_MS = 220L
        private const val RISE_DP = 8f
        private val EASE = PathInterpolator(0.2f, 0f, 0f, 1f)
    }
}
