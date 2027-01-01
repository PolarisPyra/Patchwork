package dev.patchwork.ade.android

import android.content.Context
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.hypot

/** Android owns gesture thresholds and pointer history. JNI borrows each sample until it returns. */
internal class PanPinch(
    context: Context,
    private val id: Long,
    private val pan: Boolean,
    pinch: Boolean,
    private val listenPointer: Boolean,
    private val listenPointerMove: Boolean,
    private val density: Float,
) : View.OnTouchListener, ScaleGestureDetector.SimpleOnScaleGestureListener() {
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val scale = if (pinch) ScaleGestureDetector(context, this).apply {
        isQuickScaleEnabled = false
        isStylusScaleEnabled = false
    } else null

    private val drag = FloatArray(12)
    private val zoom = FloatArray(9)
    private var velocity: VelocityTracker? = null
    private var dragging = false
    private var claimed = false
    private var cancelling = false
    private var moves = 0
    private var startX = 0f
    private var startY = 0f

    override fun onTouch(v: View, event: MotionEvent): Boolean {
        val action = event.actionMasked
        val x = event.x / density
        val y = event.y / density
        if (listenPointer) {
            when (action) {
                MotionEvent.ACTION_DOWN -> Loom.send(id, Loom.PRESS, null, x, y)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> Loom.send(id, Loom.RELEASE, null, x, y)
            }
        }
        if (listenPointerMove && action == MotionEvent.ACTION_MOVE) {
            Loom.send(id, Loom.POINTER_MOVE, null, x, y)
        }
        cancelling = action == MotionEvent.ACTION_CANCEL
        if (action == MotionEvent.ACTION_POINTER_DOWN) {
            claim(v, event)
            if (dragging) sendPan(CANCEL)
            dragging = false
        }
        scale?.onTouchEvent(event)
        when (action) {
            MotionEvent.ACTION_DOWN -> {
                reset()
                rebase(event, 0)
                if (pan) velocity = VelocityTracker.obtain()
            }
            MotionEvent.ACTION_MOVE -> if (pan && event.pointerCount == 1) {
                velocity?.addMovement(event)
                if (!dragging) {
                    if (hypot(event.x - startX, event.y - startY) <= slop) {
                        moves++
                        return claimed
                    }
                    claim(v, event)
                    dragging = true
                    drag.fill(0f)
                    drag[9] = x
                    drag[10] = y
                    drag[11] = moves.toFloat()
                    sendPan(BEGIN)
                } else {
                    drag[1] = x - drag[9]
                    drag[2] = y - drag[10]
                    velocity?.let {
                        it.computeCurrentVelocity(MILLIS_PER_SECOND)
                        drag[3] = it.xVelocity / density
                        drag[4] = it.yVelocity / density
                    }
                    sendPan(MOVE)
                }
            }
            MotionEvent.ACTION_POINTER_UP -> if (event.pointerCount == 2) {
                rebase(event, 1 - event.actionIndex)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (dragging) sendPan(if (cancelling) CANCEL else END)
                val consumed = claimed
                reset()
                return consumed
            }
        }
        return claimed
    }

    /** Let Android handle normal taps. Once claimed, cancel its pending click and pressed state. */
    private fun claim(view: View, event: MotionEvent) {
        if (claimed) return
        claimed = true
        val cancel = MotionEvent.obtain(event)
        try {
            cancel.action = MotionEvent.ACTION_CANCEL
            view.onTouchEvent(cancel)
        } finally {
            cancel.recycle()
        }
    }

    private fun rebase(event: MotionEvent, index: Int) {
        startX = event.getX(index)
        startY = event.getY(index)
        velocity?.clear()
        moves = 0
    }

    fun reset() {
        velocity?.recycle()
        velocity = null
        dragging = false
        claimed = false
    }

    private fun sendPan(state: Float) {
        drag[0] = state
        if (state != BEGIN) drag[11] = Float.NaN
        if (state == CANCEL) {
            drag[3] = 0f
            drag[4] = 0f
        }
        Loom.sendSample(id, Loom.PAN_SAMPLE, null, drag)
    }

    override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
        if (detector.currentSpan <= 0f) return false
        zoom.fill(0f)
        zoom[1] = 1f
        zoom[2] = detector.focusX / density
        zoom[3] = detector.focusY / density
        zoom[4] = detector.currentSpan / density
        zoom[5] = zoom[4]
        sendPinch(BEGIN)
        return true
    }

    override fun onScale(detector: ScaleGestureDetector): Boolean {
        val span = detector.currentSpan / density
        val factor = span / zoom[5]
        val x = detector.focusX / density
        val y = detector.focusY / density
        val elapsed = detector.timeDelta
        if (elapsed <= 0) return false
        val perSecond = MILLIS_PER_SECOND.toFloat() / elapsed
        zoom[6] = (x - zoom[2]) * perSecond
        zoom[7] = (y - zoom[3]) * perSecond
        zoom[8] = (factor - zoom[1]) * perSecond
        zoom[1] = factor
        zoom[2] = x
        zoom[3] = y
        zoom[4] = span
        sendPinch(MOVE)
        return true
    }

    override fun onScaleEnd(detector: ScaleGestureDetector) {
        sendPinch(if (cancelling) CANCEL else END)
    }

    private fun sendPinch(state: Float) {
        zoom[0] = state
        Loom.sendSample(id, Loom.PINCH_SAMPLE, null, zoom)
    }

    private companion object {
        const val MILLIS_PER_SECOND = 1000
        const val BEGIN = 1f
        const val MOVE = 2f
        const val END = 3f
        const val CANCEL = 4f
    }
}
