package dev.patchwork.ade.android

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.text.style.ReplacementSpan

/** A chip in a sent message: its text in `ink` on a rounded patch of `wash`, as Patchwork for PC draws it. */
class ChipSpan(
    private val ink: Int,
    private val wash: Int,
    private val radius: Float,
    private val pad: Float
) : ReplacementSpan() {
    private val patch = RectF()

    override fun getSize(
        paint: Paint,
        text: CharSequence,
        start: Int,
        end: Int,
        fm: Paint.FontMetricsInt?
    ): Int {
        if (fm != null) {
            paint.getFontMetricsInt(fm)
        }
        return Math.round(paint.measureText(text, start, end) + 2f * pad)
    }

    override fun draw(
        canvas: Canvas,
        text: CharSequence,
        start: Int,
        end: Int,
        x: Float,
        top: Int,
        y: Int,
        bottom: Int,
        paint: Paint
    ) {
        val width = paint.measureText(text, start, end)
        val metrics = paint.fontMetrics
        val was = paint.color
        patch.set(x, y + metrics.ascent, x + width + 2f * pad, y + metrics.descent)
        paint.color = wash
        canvas.drawRoundRect(patch, radius, radius, paint)
        paint.color = ink
        canvas.drawText(text, start, end, x + pad, y.toFloat(), paint)
        paint.color = was
    }
}
