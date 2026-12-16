package dev.patchwork.ade.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.View

/**
 * The three dots on a live call's End call button. Each follows the sound of the call a moment
 * apart, so they show that the call hears the user or is speaking.
 */
class VoiceDotsView(context: Context) : View(context) {
    private var tint = Color.WHITE
    private val levels = FloatArray(5)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

    init {
        setBackgroundColor(Color.TRANSPARENT)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    fun setTint(color: Int) {
        tint = color
        invalidate()
    }

    /** Takes the latest sound level, from 0 for silence to 1 for loud. */
    fun pushLevel(raw: Float) {
        System.arraycopy(levels, 1, levels, 0, levels.size - 1)
        levels[levels.size - 1] = raw.coerceIn(0f, 1f)
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        if (width == 0 || height == 0) return
        // Three dots a dot's width apart fill the view's width.
        val radius = width / 8f
        val cy = height / 2f
        for (i in 0 until 3) {
            val level = levels[i * 2]
            val alpha = (Color.alpha(tint) * (0.45f + 0.55f * level)).toInt()
            paint.color = (alpha shl 24) or (tint and 0x00FFFFFF)
            canvas.drawCircle(radius + i * 3f * radius, cy, radius, paint)
        }
    }
}
