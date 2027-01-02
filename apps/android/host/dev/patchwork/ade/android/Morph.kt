package dev.patchwork.ade.android

import android.graphics.Rect
import android.view.View
import android.view.ViewGroup
import java.util.IdentityHashMap

/**
 * A layout change of one subtree, played along the keyboard's own insets animation: every view in
 * the subtree is placed at the bounds it had when the change arrived, blended into the bounds the
 * new layout gives it, by the animation's progress: 0 at its start and 1 at its end.
 *
 * The subtree is the one the guest marks with the `morph` property. Bounds are kept in each view's
 * parent coordinates, so every Flex in the subtree places its children through [bounds], and the
 * subtree's root measures through [rootHeight]. Paddings that change (a field making room for the
 * buttons beside it, say) blend the same way through [applyPads].
 *
 * Nothing here has a clock of its own: the caller sets [progress] from the running insets
 * animation, so the change moves exactly as far as the keyboard has.
 */
class Morph(val root: View, private val start: Snapshot, var end: Snapshot) {
    var progress = 0f

    /** The guest changed the destination while the keyboard was still moving. */
    fun retarget(next: Snapshot) {
        end = next
    }

    private val scratch = Rect()

    /** Where [child] sits this frame, or null when it stays where the new layout puts it. */
    fun bounds(child: View): Rect? {
        val from = start.bounds[child] ?: return null
        val to = end.bounds[child] ?: return null
        if (from == to) {
            return null
        }
        scratch.set(
            blend(from.left, to.left),
            blend(from.top, to.top),
            blend(from.right, to.right),
            blend(from.bottom, to.bottom),
        )
        return scratch
    }

    /** The height the subtree's root measures to, blended between the two layouts. */
    fun rootHeight(natural: Int): Int {
        return blend(start.height, natural)
    }

    /** Gives every view whose padding changed the padding it has this frame. */
    fun applyPads() {
        for ((view, to) in end.pad) {
            val from = start.pad[view] ?: continue
            if (from.contentEquals(to)) {
                continue
            }
            val left = blend(from[0], to[0])
            val top = blend(from[1], to[1])
            val right = blend(from[2], to[2])
            val bottom = blend(from[3], to[3])
            if (view.paddingLeft != left ||
                view.paddingTop != top ||
                view.paddingRight != right ||
                view.paddingBottom != bottom
            ) {
                view.setPadding(left, top, right, bottom)
                if (view is android.widget.TextView) {
                    Loom.relayoutNow(view)
                }
            }
        }
    }

    /** Puts the subtree's views back on the paddings the new layout gave them. */
    fun restorePads() {
        for ((view, to) in end.pad) {
            if (view.paddingLeft != to[0] ||
                view.paddingTop != to[1] ||
                view.paddingRight != to[2] ||
                view.paddingBottom != to[3]
            ) {
                view.setPadding(to[0], to[1], to[2], to[3])
                if (view is android.widget.TextView) {
                    Loom.relayoutNow(view)
                }
            }
        }
    }

    /** Hands this morph to every Flex in the subtree, and to nothing when `on` is false. */
    fun attach(on: Boolean) {
        if (root is Flex) {
            root.morph = if (on) this else null
        }
        each(root) { view ->
            if (view is Flex) {
                view.morph = if (on) this else null
            }
        }
    }

    private fun blend(a: Int, b: Int): Int {
        return Math.round(a + (b - a) * progress)
    }

    /** The bounds and paddings of a subtree at one moment, and its root's height. */
    class Snapshot(
        val bounds: IdentityHashMap<View, Rect>,
        val pad: IdentityHashMap<View, IntArray>,
        val height: Int,
    ) {
        /** Whether every view this snapshot and `other` share sits at the same bounds. */
        fun matches(other: Snapshot): Boolean {
            if (height != other.height) {
                return false
            }
            for ((view, bounds) in bounds) {
                val there = other.bounds[view] ?: continue
                if (bounds != there) {
                    return false
                }
            }
            return true
        }
    }

    companion object {
        /** Reads the bounds and paddings of every view under `root`. */
        fun capture(root: View): Snapshot {
            val bounds = IdentityHashMap<View, Rect>()
            val pad = IdentityHashMap<View, IntArray>()
            each(root) { view ->
                bounds[view] =
                    Rect(view.left, view.top, view.right, view.bottom)
                pad[view] =
                    intArrayOf(
                        view.paddingLeft,
                        view.paddingTop,
                        view.paddingRight,
                        view.paddingBottom,
                    )
            }
            return Snapshot(bounds, pad, root.height)
        }

        private fun each(root: View, visit: (View) -> Unit) {
            val group = root as? ViewGroup ?: return
            for (i in 0 until group.childCount) {
                val child = group.getChildAt(i)
                visit(child)
                each(child, visit)
            }
        }
    }
}
