package dev.patchwork.ade.android

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.RectF
import android.os.SystemClock
import android.view.View

/**
 * The round download button. At rest it is the filled circle and arrow. While a download runs
 * it eases into a circular progress ring in the same box: a track, and an arc for the known
 * amount, or a spinning arc when the amount is unknown.
 *
 * [setProgress] takes 0 to 1 for a known amount, a negative value while it is unknown, and
 * anything above 1 for the resting button. The guest sends 2 for that rest.
 */
class DownloadSpinnerView(context: Context) : View(context) {
    private val density = context.resources.displayMetrics.density
    private val strokeWidth = STROKE_DP * density
    private val iconSide = (ICON_DP * density).toInt().coerceAtLeast(1)

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
    }
    private val iconPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { isFilterBitmap = true }
    private val arc = RectF()

    private var active = Color.BLACK
    private var track = Color.BLACK
    private var glyph = Color.WHITE
    private var icon: Bitmap? = null

    /** The progress asked for: 0 to 1, negative while unknown, above 1 at rest. */
    private var target = REST

    /** The progress drawn, easing toward a known [target]. */
    private var shown = 0f
    private var moveFrom = 0f
    private var moveStart = 0L

    /** 0 is the button, 1 is the ring. */
    private var phase = 0f
    private var phaseFrom = 0f
    private var phaseTo = 0f
    private var phaseStart = 0L

    /** 0 draws the known arc, 1 draws the spinning arc. */
    private var spin = 0f
    private var spinFrom = 0f
    private var spinTo = 0f
    private var spinStart = 0L
    private var spinAngle = 0f
    private var lastDraw = 0L
    private var primed = false

    init {
        setBackgroundColor(Color.TRANSPARENT)
    }

    fun setProgress(value: Float) {
        val now = SystemClock.uptimeMillis()
        if (!primed) {
            primed = true
            target = value
            snap(now)
            invalidate()
            return
        }
        if (value == target) return
        val idle = value > 1f
        val unknown = value < 0f
        if (idle != (phaseTo == 0f)) {
            phaseFrom = phase
            phaseTo = if (idle) 0f else 1f
            phaseStart = now
        }
        if (unknown != (spinTo == 1f)) {
            spinFrom = spin
            spinTo = if (unknown) 1f else 0f
            spinStart = now
        }
        if (!idle && !unknown) {
            moveFrom = shown
            moveStart = now
        }
        target = value
        invalidate()
    }

    fun setActive(color: Int) {
        active = color
        invalidate()
    }

    fun setTrack(color: Int) {
        track = color
        invalidate()
    }

    fun setGlyph(color: Int) {
        glyph = color
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        if (w <= 0f || h <= 0f) return
        val now = SystemClock.uptimeMillis()
        val moving = !Loom.motionReduced && ValueAnimator.areAnimatorsEnabled()
        val idle = target > 1f
        val unknown = target < 0f

        phase = blend(phaseFrom, phaseTo, phaseStart, PHASE_MS, now, moving)
        if (phase == phaseTo) phaseFrom = phase
        spin = blend(spinFrom, spinTo, spinStart, SPIN_MIX_MS, now, moving)
        if (spin == spinTo) spinFrom = spin

        if (!idle && !unknown) {
            val goal = target.coerceIn(0f, 1f)
            if (!moving) {
                shown = goal
            } else {
                val t = ((now - moveStart).toFloat() / MOVE_MS).coerceIn(0f, 1f)
                shown = if (t >= 1f) goal else moveFrom + (goal - moveFrom) * easeOut(t)
            }
            if (shown == goal) moveFrom = shown
        }

        val cx = w / 2f
        val cy = h / 2f
        val buttonR = minOf(w, h) / 2f

        val fillAlpha = (1f - (phase - 0.12f) / 0.7f).coerceIn(0f, 1f)
        if (fillAlpha > 0f) {
            fill.color = fade(active, fillAlpha)
            canvas.drawCircle(cx, cy, buttonR * (1f - 0.05f * phase), fill)
        }

        val iconAlpha = (1f - phase / 0.62f).coerceIn(0f, 1f)
        if (iconAlpha > 0f) {
            val bitmap = icon()
            if (bitmap != null) {
                val scale = 1f - 0.14f * phase
                iconPaint.colorFilter =
                    PorterDuffColorFilter(fade(glyph, iconAlpha), PorterDuff.Mode.SRC_IN)
                canvas.save()
                canvas.translate(cx, cy)
                canvas.scale(scale, scale)
                canvas.drawBitmap(
                    bitmap,
                    -bitmap.width / 2f,
                    -bitmap.height / 2f,
                    iconPaint,
                )
                canvas.restore()
            }
        }

        val ringAlpha = ((phase - 0.18f) / 0.82f).coerceIn(0f, 1f)
        if (ringAlpha > 0f) {
            val ringR = (buttonR - strokeWidth / 2f) * (0.64f + 0.36f * phase)
            stroke.strokeWidth = strokeWidth
            arc.set(cx - ringR, cy - ringR, cx + ringR, cy + ringR)
            stroke.color = fade(track, ringAlpha)
            canvas.drawOval(arc, stroke)

            val det = shown.coerceIn(0f, 1f) * 360f
            val sweep = det + (SPIN_SWEEP - det) * spin
            if (moving && spin > 0f && lastDraw != 0L) {
                val dt = (now - lastDraw).coerceAtMost(48L).toFloat()
                spinAngle = (spinAngle + 360f * dt / SPIN_MS) % 360f
            }
            val start = -90f + spinAngle * spin
            stroke.color = fade(active, ringAlpha)
            if (sweep >= 359.5f && spin < 0.01f) {
                canvas.drawOval(arc, stroke)
            } else if (sweep > 0.5f) {
                canvas.drawArc(arc, start, sweep, false, stroke)
            }
        }

        lastDraw = now
        val spinning = unknown && moving && phase > 0f
        val easing = phase != phaseTo || spin != spinTo ||
            (!idle && !unknown && shown != target.coerceIn(0f, 1f))
        if (spinning || easing) {
            postInvalidateOnAnimation()
        }
    }

    private fun snap(now: Long) {
        val idle = target > 1f
        val unknown = target < 0f
        phase = if (idle) 0f else 1f
        phaseFrom = phase
        phaseTo = phase
        phaseStart = now
        spin = if (unknown) 1f else 0f
        spinFrom = spin
        spinTo = spin
        spinStart = now
        shown = if (target in 0f..1f) target else 0f
        moveFrom = shown
        moveStart = now
    }

    private fun icon(): Bitmap? {
        icon?.let { return it }
        val pixels = try {
            Loom.nativeSvg("icons/download-simple.svg", iconSide)
        } catch (_: UnsatisfiedLinkError) {
            null
        } ?: return null
        if (pixels.size != iconSide * iconSide) return null
        return Bitmap.createBitmap(pixels, iconSide, iconSide, Bitmap.Config.ARGB_8888)
            .also { icon = it }
    }

    private companion object {
        const val REST = 2f
        const val STROKE_DP = 3f
        const val ICON_DP = 20f
        const val PHASE_MS = 420f
        const val MOVE_MS = 280f
        const val SPIN_MIX_MS = 360f
        const val SPIN_MS = 1100f
        const val SPIN_SWEEP = 108f

        fun blend(
            from: Float,
            to: Float,
            start: Long,
            duration: Float,
            now: Long,
            moving: Boolean,
        ): Float {
            if (!moving || from == to) return to
            val t = ((now - start).toFloat() / duration).coerceIn(0f, 1f)
            return if (t >= 1f) to else from + (to - from) * easeInOut(t)
        }

        fun easeInOut(t: Float): Float {
            val x = t.coerceIn(0f, 1f)
            return if (x < 0.5f) {
                4f * x * x * x
            } else {
                val u = -2f * x + 2f
                1f - u * u * u / 2f
            }
        }

        fun easeOut(t: Float): Float {
            val x = 1f - t.coerceIn(0f, 1f)
            return 1f - x * x * x
        }

        fun fade(color: Int, alpha: Float): Int {
            val a = (Color.alpha(color) * alpha.coerceIn(0f, 1f)).toInt().coerceIn(0, 255)
            return (color and 0x00FFFFFF) or (a shl 24)
        }
    }
}
