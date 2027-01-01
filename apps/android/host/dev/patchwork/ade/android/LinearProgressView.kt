package dev.patchwork.ade.android

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.RectF
import android.os.SystemClock
import android.view.View
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/**
 * Material 3 Expressive's linear progress indicator, laid out as Compose's
 * LinearWavyProgressIndicator draws it: a 4 dp round-capped wave for the active part, a 4 dp
 * round-capped track, a 4 dp gap between them and a stop indicator dot at the trailing end. The
 * wave flattens below 10% and above 95% of the way, moves one wavelength a second, and holds
 * still when motion is reduced.
 *
 * The view stands 10 dp tall, the indicator's large height, so the 3 dp wave peaks fit.
 */
class LinearProgressView(context: Context) : View(context) {
    private val density = context.resources.displayMetrics.density
    private val strokeWidth = ACTIVE_THICKNESS_DP * density
    private val stopSize = STOP_SIZE_DP * density
    private val gap = GAP_DP * density
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeWidth = this@LinearProgressView.strokeWidth
    }
    private val dot = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }

    /** The progress asked for, from 0 to 1, or negative while the amount is unknown. */
    private var target = -1f

    /** The progress drawn, easing toward [target] over [MOVE_MS]. */
    private var shown = 0f
    private var moveFrom = 0f
    private var moveStart = 0L

    /** How tall the wave is: 0 for a flat line, 1 for the full wave, easing to its target. */
    private var amplitudeFrom = 0f
    private var amplitudeTo = 0f
    private var amplitudeStart = 0L

    private var active = Color.BLACK
    private var track = Color.BLACK
    private val waveOrigin = SystemClock.uptimeMillis()
    private var lineOrigin = SystemClock.uptimeMillis()

    private val fullPath = Path()
    private val measure = PathMeasure()
    private val trackPath = Path()
    private val segments = arrayOf(Path(), Path())
    private val bounds = RectF()
    private val transform = Matrix()
    private var capWidth = 0f
    private var pathScale = 1f
    private var cachedWidth = -1f
    private var cachedHeight = -1f
    private var cachedWavelength = -1f
    private var cachedWavy = false

    /** How far along it is, from 0 to 1, or negative while it is unknown (indeterminate). */
    fun setProgress(value: Float) {
        if (value == target) return
        val now = SystemClock.uptimeMillis()
        if (value < 0f) {
            if (target >= 0f) {
                lineOrigin = now
            }
        } else {
            moveFrom = if (target < 0f) 0f else shown
            shown = moveFrom
            moveStart = now
        }
        target = value
        invalidate()
    }

    /** Colors the active wave and the stop indicator. */
    fun setActive(color: Int) {
        active = color
        invalidate()
    }

    /** Colors the track. */
    fun setTrack(color: Int) {
        track = color
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        if (w <= 0f || h <= 0f) return
        val now = SystemClock.uptimeMillis()
        val moving = !Loom.motionReduced && ValueAnimator.areAnimatorsEnabled()
        val unknown = target < 0f
        var needsFrame = false

        if (!moving) {
            shown = if (unknown) 0f else target.coerceIn(0f, 1f)
            moveFrom = shown
            moveStart = now
        } else if (unknown) {
            shown = 0f
            needsFrame = true
        } else {
            val span = now - moveStart
            if (span >= MOVE_MS) {
                shown = target
                moveFrom = shown
            } else {
                shown = moveFrom + (target - moveFrom) * (span / MOVE_MS)
                needsFrame = true
            }
        }

        val want = amplitudeTarget(unknown)
        if (!moving) {
            amplitudeFrom = want
            amplitudeTo = want
        } else if (want != amplitudeTo) {
            amplitudeFrom = amplitudeAt(now)
            amplitudeTo = want
            amplitudeStart = now
        }
        if (moving && amplitudeFrom != amplitudeTo && now - amplitudeStart >= AMPLITUDE_MS) {
            amplitudeFrom = amplitudeTo
        }
        val amplitude = if (moving) amplitudeAt(now) else amplitudeTo
        if (moving && amplitudeFrom != amplitudeTo) {
            needsFrame = true
        }

        val wavelength = (if (unknown) INDETERMINATE_WAVELENGTH_DP else WAVELENGTH_DP) * density
        val waveOffset = if (moving && amplitude > 0f) {
            (now - waveOrigin) % WAVE_CYCLE_MS / WAVE_CYCLE_MS
        } else {
            0f
        }
        if (moving && amplitude > 0f) {
            needsFrame = true
        }

        val wavy = amplitude > 0f
        if (w != cachedWidth || h != cachedHeight || wavelength != cachedWavelength ||
            wavy != cachedWavy
        ) {
            buildPaths(w, h, wavelength, wavy)
            cachedWidth = w
            cachedHeight = h
            cachedWavelength = wavelength
            cachedWavy = wavy
        }

        val fractions: FloatArray
        val count: Int
        if (unknown) {
            if (moving) {
                val play = (now - lineOrigin).toFloat() % LINE_CYCLE_MS
                fractions = floatArrayOf(
                    line(play, FIRST_TAIL_DELAY_MS, FIRST_DURATION_MS),
                    line(play, 0f, FIRST_DURATION_MS),
                    line(play, SECOND_TAIL_DELAY_MS, SECOND_DURATION_MS),
                    line(play, SECOND_HEAD_DELAY_MS, SECOND_DURATION_MS)
                )
                count = 2
            } else {
                // Held still, a fixed stretch mid track still shows something is going on.
                fractions = floatArrayOf(0.3f, 0.6f)
                count = 1
            }
        } else {
            fractions = floatArrayOf(0f, shown)
            count = 1
        }

        updateSegments(w, h, wavelength, fractions, count, amplitude, waveOffset)
        stroke.color = track
        canvas.drawPath(trackPath, stroke)
        stroke.color = active
        for (i in 0 until count) {
            canvas.drawPath(segments[i], stroke)
        }
        if (!unknown) {
            drawStop(canvas, shown, w, h)
        }
        if (needsFrame) {
            postInvalidateOnAnimation()
        }
    }

    /** The wave's wanted height: flat at both ends, a full wave through the middle. */
    private fun amplitudeTarget(unknown: Boolean): Float =
        if (!unknown && (shown <= 0.1f || shown >= 0.95f)) 0f else 1f

    private fun amplitudeAt(now: Long): Float {
        if (amplitudeFrom == amplitudeTo) return amplitudeFrom
        val t = ((now - amplitudeStart).toFloat() / AMPLITUDE_MS).coerceIn(0f, 1f)
        val eased = if (amplitudeTo > amplitudeFrom) {
            ease(STANDARD_EASING, t)
        } else {
            ease(ACCELERATE_EASING, t)
        }
        return amplitudeFrom + (amplitudeTo - amplitudeFrom) * eased
    }

    /** A line's place through the indeterminate cycle, starting at `delay` over `duration`. */
    private fun line(play: Float, delay: Float, duration: Float): Float =
        ease(ACCELERATE_EASING, ((play - delay) / duration).coerceIn(0f, 1f))

    /**
     * Builds the full wave across the width plus two wavelengths, then cuts segments of it to
     * draw the progress, as Compose's LinearProgressDrawingCache does.
     */
    private fun buildPaths(w: Float, h: Float, wavelength: Float, wavy: Boolean) {
        capWidth = if (h > w) 0f else strokeWidth / 2f
        fullPath.rewind()
        fullPath.moveTo(0f, 0f)
        if (!wavy) {
            fullPath.lineTo(w, 0f)
        } else {
            val half = wavelength / 2f
            var anchorX = half
            var controlX = half / 2f
            var controlY = h - strokeWidth
            val end = w + wavelength * 2f
            while (anchorX <= end) {
                fullPath.quadTo(controlX, controlY, anchorX, 0f)
                anchorX += half
                controlX += half
                controlY = -controlY
            }
        }
        fullPath.offset(0f, h / 2f)
        fullPath.computeBounds(bounds, true)
        measure.setPath(fullPath, false)
        pathScale = measure.length / (bounds.width() + 0.00000001f)
    }

    /** Cuts the drawn progress segments and the track left of them for this frame. */
    private fun updateSegments(
        w: Float,
        h: Float,
        wavelength: Float,
        fractions: FloatArray,
        count: Int,
        amplitude: Float,
        waveOffset: Float
    ) {
        val halfHeight = h / 2f
        var activeGap = gap
        var activeVisible = false
        var nextEnd = w - capWidth
        trackPath.rewind()
        trackPath.moveTo(nextEnd, halfHeight)
        val ceiling = max(capWidth, w - capWidth)
        for (i in 0 until count) {
            val path = segments[i]
            path.rewind()
            val tailFraction = fractions[i * 2]
            val headFraction = fractions[i * 2 + 1]
            val barTail = tailFraction * w
            val barHead = headFraction * w
            if (i == 0) {
                activeGap = if (barHead < capWidth) 0f else min(barHead - capWidth, gap)
                activeVisible = barHead >= capWidth
            }
            val head = barHead.coerceIn(capWidth, ceiling)
            val tail = barTail.coerceIn(capWidth, ceiling)
            if (abs(headFraction - tailFraction) > 0f) {
                val shift = if (amplitude != 0f) waveOffset * wavelength else 0f
                val from = (tail + shift) * pathScale
                val to = (head + shift) * pathScale
                if (to > from) {
                    measure.getSegment(from, to, path, true)
                }
                transform.reset()
                if (amplitude != 1f) {
                    transform.postScale(1f, amplitude)
                }
                transform.postTranslate(
                    if (shift > 0f) -shift else 0f,
                    (1f - amplitude) * halfHeight
                )
                path.transform(transform)
            }
            val space = if (activeVisible) activeGap + capWidth * 2f else activeGap
            if (nextEnd > head + space) {
                trackPath.lineTo(max(capWidth, head + space), halfHeight)
            }
            if (barHead > barTail) {
                nextEnd = max(capWidth, tail - space)
                trackPath.moveTo(nextEnd, halfHeight)
            }
        }
        if (nextEnd > capWidth) {
            trackPath.lineTo(capWidth, halfHeight)
        }
    }

    /** The dot at the end of the track, which shrinks as the wave reaches it. */
    private fun drawStop(canvas: Canvas, end: Float, w: Float, h: Float) {
        var size = min(strokeWidth, stopSize)
        val extra = if (size == strokeWidth) 0f else strokeWidth / 4f
        var x = w - size - extra
        val progressX = w * end + capWidth
        if (x <= progressX) {
            size = max(0f, size - (progressX - x))
            x = progressX
        }
        if (size <= 0f) return
        dot.color = active
        canvas.drawCircle(x + size / 2f, h / 2f, size / 2f, dot)
    }

    private companion object {
        const val ACTIVE_THICKNESS_DP = 4f
        const val STOP_SIZE_DP = 4f
        const val GAP_DP = 4f
        const val WAVELENGTH_DP = 40f
        const val INDETERMINATE_WAVELENGTH_DP = 20f
        const val WAVE_CYCLE_MS = 1000f
        const val MOVE_MS = 500f
        const val AMPLITUDE_MS = 500f
        const val LINE_CYCLE_MS = 1750f
        const val FIRST_DURATION_MS = 1000f
        const val FIRST_TAIL_DELAY_MS = 250f
        const val SECOND_DURATION_MS = 850f
        const val SECOND_HEAD_DELAY_MS = 650f
        const val SECOND_TAIL_DELAY_MS = 900f

        /** Material 3's standard easing, used as the wave rises. */
        val STANDARD_EASING = floatArrayOf(0.2f, 0f, 0f, 1f)

        /** Material 3's emphasized accelerate easing, used as the wave falls and for the lines. */
        val ACCELERATE_EASING = floatArrayOf(0.3f, 0f, 0.8f, 0.15f)

        fun ease(bezier: FloatArray, fraction: Float): Float {
            if (fraction <= 0f) return 0f
            if (fraction >= 1f) return 1f
            var lo = 0f
            var hi = 1f
            var t = fraction
            repeat(24) {
                t = (lo + hi) / 2f
                if (curve(bezier[0], bezier[2], t) < fraction) lo = t else hi = t
            }
            return curve(bezier[1], bezier[3], t)
        }

        fun curve(p1: Float, p2: Float, t: Float): Float {
            val u = 1f - t
            return 3f * u * u * t * p1 + 3f * u * t * t * p2 + t * t * t
        }
    }
}
