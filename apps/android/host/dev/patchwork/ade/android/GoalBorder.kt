package dev.patchwork.ade.android

import android.animation.ValueAnimator
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.SweepGradient
import android.graphics.drawable.Drawable
import android.os.SystemClock
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.min

/**
 * The border of a box whose chat is pursuing a goal: every hue around its edge, turning once a
 * lap, as Patchwork for PC draws it. It holds still when the system turns animations off.
 */
class GoalBorder(val radius: Float, private val density: Float) : Drawable() {
    private val start = SystemClock.uptimeMillis()
    private val edge = RectF()
    private val turn = Matrix()
    private val line = stroke(STROKE)
    private val glow = stroke(STROKE + GLOW)
    private var lineShader: SweepGradient? = null
    private var glowShader: SweepGradient? = null

    private fun stroke(width: Float): Paint {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = width * density
        return paint
    }

    override fun onBoundsChange(bounds: Rect) {
        edge.set(
            bounds.left + density,
            bounds.top + density,
            bounds.right - density,
            bounds.bottom - density
        )
        val lineShader = SweepGradient(edge.centerX(), edge.centerY(), hues(255), null)
        val glowShader = SweepGradient(edge.centerX(), edge.centerY(), hues(GLOW_ALPHA), null)
        line.shader = lineShader
        glow.shader = glowShader
        this.lineShader = lineShader
        this.glowShader = glowShader
    }

    override fun draw(canvas: Canvas) {
        val moving = !Loom.motionReduced && ValueAnimator.areAnimatorsEnabled()
        val phase = if (moving) {
            ((SystemClock.uptimeMillis() - start) % LAP_MS).toFloat() / LAP_MS
        } else {
            0f
        }
        turn.setRotate(phase * 360f, edge.centerX(), edge.centerY())
        lineShader?.setLocalMatrix(turn)
        glowShader?.setLocalMatrix(turn)
        val corner = (radius - density).coerceIn(0f, min(edge.width(), edge.height()) / 2f)
        canvas.drawRoundRect(edge, corner, corner, glow)
        canvas.drawRoundRect(edge, corner, corner, line)
        if (moving) {
            invalidateSelf()
        }
    }

    override fun setAlpha(alpha: Int) {}

    override fun setColorFilter(colorFilter: ColorFilter?) {}

    @Deprecated("Deprecated in Java")
    override fun getOpacity(): Int = PixelFormat.TRANSLUCENT

    private companion object {
        const val LAP_MS = 8000L
        const val STROKE = 2f
        const val GLOW = 4f
        const val GLOW_ALPHA = 41
        const val STOPS = 24
        const val SATURATION = 0.78f
        const val LIGHTNESS = 0.72f

        fun hues(alpha: Int): IntArray = IntArray(STOPS + 1) { index ->
            val hue = index.toFloat() / STOPS
            val lightness = min(LIGHTNESS + 0.08f * cos(2f * PI.toFloat() * hue), 1f)
            hsl(hue, SATURATION, lightness, alpha)
        }

        fun hsl(hue: Float, saturation: Float, lightness: Float, alpha: Int): Int {
            val chroma = (1f - abs(2f * lightness - 1f)) * saturation
            val sector = hue * 6f
            val second = chroma * (1f - abs(sector % 2f - 1f))
            val (r, g, b) = when (sector.toInt() % 6) {
                0 -> Triple(chroma, second, 0f)
                1 -> Triple(second, chroma, 0f)
                2 -> Triple(0f, chroma, second)
                3 -> Triple(0f, second, chroma)
                4 -> Triple(second, 0f, chroma)
                else -> Triple(chroma, 0f, second)
            }
            val lift = lightness - chroma / 2f
            return Color.argb(
                alpha,
                ((r + lift) * 255f).toInt().coerceIn(0, 255),
                ((g + lift) * 255f).toInt().coerceIn(0, 255),
                ((b + lift) * 255f).toInt().coerceIn(0, 255)
            )
        }
    }
}
