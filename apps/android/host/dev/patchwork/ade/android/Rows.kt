package dev.patchwork.ade.android

import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import java.util.WeakHashMap

class Rows(private val mostArrived: Int) {
    private val tops = WeakHashMap<View, Int>()
    private var shown = false

    fun settle(parent: ViewGroup) {
        val density = parent.resources.displayMetrics.density
        val arrived = ArrayList<View>()
        for (i in 0 until parent.childCount) {
            val child = parent.getChildAt(i)
            if (child.visibility == View.GONE) {
                continue
            }
            val was = tops.put(child, child.top)
            if (!shown) {
                continue
            }
            if (was == null) {
                arrived.add(child)
            } else if (was != child.top) {
                child.translationY += (was - child.top).toFloat()
                child.animate().translationY(0f).setDuration(MOVE_MS).setInterpolator(EASE).start()
            }
        }
        if (arrived.size in 1..mostArrived) {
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
