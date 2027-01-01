package dev.patchwork.ade.android

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Shader
import android.os.SystemClock
import android.widget.TextView
import kotlin.math.max
import kotlin.math.roundToInt

class ShimmerTextView(context: Context) : TextView(context) {
    private var shimmerEnabled = false
    private var baseColor = Color.BLACK
    private var highlightColor = Color.WHITE
    private var fallbackColor = Color.BLACK
    private var shader: LinearGradient? = null
    private var shaderBase = 0
    private var shaderHighlight = 0
    private var shaderBand = 0f
    private val sweep = Matrix()

    override fun setTextColor(color: Int) {
        baseColor = color
        applyEffectiveColor()
        invalidate()
    }

    fun setShimmer(enabled: Boolean) {
        if (shimmerEnabled == enabled) {
            return
        }
        shimmerEnabled = enabled
        if (!enabled) {
            paint.shader = null
        }
        applyEffectiveColor()
        invalidate()
    }

    fun setShimmerHighlight(color: Int) {
        if (highlightColor == color) {
            return
        }
        highlightColor = color
        if (shimmerEnabled) {
            invalidate()
        }
    }

    fun setShimmerFallback(color: Int) {
        if (fallbackColor == color) {
            return
        }
        fallbackColor = color
        applyEffectiveColor()
        if (shimmerEnabled) {
            invalidate()
        }
    }

    private fun applyEffectiveColor() {
        val target = if (shimmerEnabled && (Loom.motionReduced || !ValueAnimator.areAnimatorsEnabled())) {
            fallbackColor
        } else {
            baseColor
        }
        super.setTextColor(target)
    }

    override fun onDraw(canvas: Canvas) {
        val animate = shimmerEnabled && !Loom.motionReduced && ValueAnimator.areAnimatorsEnabled() && width > 0
        if (animate) {
            val band = max(width * 0.45f, 120f * resources.displayMetrics.density)
            val edge = if (baseColor == highlightColor) {
                Color.argb(
                    (Color.alpha(baseColor) * 0.5f).roundToInt().coerceIn(0, 255),
                    Color.red(baseColor),
                    Color.green(baseColor),
                    Color.blue(baseColor)
                )
            } else {
                baseColor
            }
            if (shader == null || shaderBase != edge || shaderHighlight != highlightColor || shaderBand != band) {
                shader = LinearGradient(
                    0f,
                    0f,
                    band,
                    0f,
                    intArrayOf(edge, highlightColor, edge),
                    floatArrayOf(0f, 0.5f, 1f),
                    Shader.TileMode.CLAMP
                )
                shaderBase = edge
                shaderHighlight = highlightColor
                shaderBand = band
            }
            val phase = (SystemClock.uptimeMillis() % PERIOD_MS).toFloat() / PERIOD_MS
            val dx = -band + phase * (width + 2f * band)
            sweep.setTranslate(dx, 0f)
            shader?.setLocalMatrix(sweep)
            paint.shader = shader
            super.onDraw(canvas)
            postInvalidateOnAnimation()
        } else {
            if (paint.shader != null) {
                paint.shader = null
            }
            applyEffectiveColor()
            super.onDraw(canvas)
        }
    }

    override fun onDetachedFromWindow() {
        paint.shader = null
        super.onDetachedFromWindow()
    }

    private companion object {
        const val PERIOD_MS = 2500L
    }
}
