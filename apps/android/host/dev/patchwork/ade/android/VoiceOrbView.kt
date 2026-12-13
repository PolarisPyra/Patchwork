package dev.patchwork.ade.android

import android.content.Context
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.RadialGradient
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.graphics.SweepGradient
import android.os.Build
import android.provider.Settings
import android.view.Choreographer
import android.view.View
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.min
import kotlin.math.sin

class VoiceOrbView(context: Context) : View(context) {
    private var phase = "listening"
    private var accentColor = Color.rgb(122, 162, 247)
    private var surfaceColor = Color.rgb(16, 17, 22)
    private var inkColor = Color.WHITE

    private var time = 0f
    private var lastFrameNanos = 0L
    private var level = 0f
    private var targetLevel = 0f
    private var speechPulse = 0f
    private var speed = 1.0f
    private var energy = 0.65f
    private var scale = 1.0f
    private var dim = 0f
    private var running = false

    private val shaderPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val runtimeShader: Any? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            runCatching { RuntimeShader(ORB_AGSL) }.getOrNull()
        } else {
            null
        }

    private val fallbackCorePaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val fallbackRimPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
    }
    private val fallbackRibbonPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        xfermode = PorterDuffXfermode(PorterDuff.Mode.SCREEN)
    }
    private val fallbackClip = Path()
    private val fallbackCurve = Path()

    private val frameCallback = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!running) return
            val dt =
                if (lastFrameNanos == 0L) {
                    1f / 60f
                } else {
                    ((frameTimeNanos - lastFrameNanos) / 1_000_000_000f).coerceIn(0.001f, 0.05f)
                }
            lastFrameNanos = frameTimeNanos
            step(dt)
            invalidate()
            if (!reducedMotion()) {
                Choreographer.getInstance().postFrameCallback(this)
            } else {
                running = false
            }
        }
    }

    init {
        setWillNotDraw(false)
        setBackgroundColor(Color.TRANSPARENT)
        setLayerType(LAYER_TYPE_HARDWARE, null)
    }

    fun setPhase(value: String?) {
        val next = value ?: "listening"
        if (phase != next) {
            phase = next
            if (next == "muted") {
                targetLevel = 0f
            }
            invalidate()
        }
    }

    fun setAccent(color: Int) {
        accentColor = color
        invalidate()
    }

    fun setSurface(color: Int) {
        surfaceColor = color
        invalidate()
    }

    fun setInk(color: Int) {
        inkColor = color
        invalidate()
    }

    fun pushLevel(raw: Float) {
        targetLevel = raw.coerceIn(0f, 1f)
    }

    fun pushSpeechPulse(strength: Float) {
        speechPulse = maxOf(speechPulse, strength.coerceIn(0f, 1f))
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        startLoop()
    }

    override fun onDetachedFromWindow() {
        stopLoop()
        super.onDetachedFromWindow()
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility == VISIBLE && isAttachedToWindow) {
            startLoop()
        } else {
            stopLoop()
        }
    }

    private fun startLoop() {
        if (running) return
        running = true
        lastFrameNanos = 0L
        Choreographer.getInstance().postFrameCallback(frameCallback)
    }

    private fun stopLoop() {
        if (!running) return
        running = false
        Choreographer.getInstance().removeFrameCallback(frameCallback)
    }

    private fun reducedMotion(): Boolean {
        val s =
            try {
                Settings.Global.getFloat(
                    context.contentResolver,
                    Settings.Global.ANIMATOR_DURATION_SCALE,
                    1f,
                )
            } catch (_: Throwable) {
                1f
            }
        return s == 0f
    }

    private fun step(dt: Float) {
        val wantSpeed: Float
        val wantEnergy: Float
        val wantScale: Float
        val wantDim: Float
        when (phase) {
            "speaking" -> {
                wantSpeed = 1.65f
                wantEnergy = 1.0f
                wantScale = 1.04f
                wantDim = 0.0f
            }
            "thinking" -> {
                wantSpeed = 1.95f
                wantEnergy = 0.85f
                wantScale = 0.99f
                wantDim = 0.04f
            }
            "muted" -> {
                wantSpeed = 0.25f
                wantEnergy = 0.25f
                wantScale = 0.93f
                wantDim = 0.78f
            }
            "starting" -> {
                wantSpeed = 0.9f
                wantEnergy = 0.55f
                wantScale = 0.96f
                wantDim = 0.22f
            }
            else -> {
                wantSpeed = 1.05f
                wantEnergy = 0.72f
                wantScale = 1.0f
                wantDim = 0.0f
            }
        }

        val k = 1f - exp(-dt * 4.5f)
        speed += (wantSpeed - speed) * k
        energy += (wantEnergy - energy) * k
        scale += (wantScale - scale) * k
        dim += (wantDim - dim) * k

        speechPulse *= exp(-dt * 5.2f)
        val synth =
            if (phase == "speaking") {
                val wave =
                    0.30f +
                        0.22f * sin(time * 4.3f) +
                        0.16f * sin(time * 7.1f + 1.2f) +
                        0.10f * sin(time * 11.4f + 2.4f)
                (wave * 0.65f + speechPulse * 0.65f).coerceIn(0f, 1f)
            } else if (phase == "thinking") {
                (0.18f + 0.12f * sin(time * 2.8f)).coerceIn(0f, 1f)
            } else if (phase == "muted") {
                0f
            } else {
                targetLevel
            }

        val attack = if (synth > level) 15f else 6.0f
        level += (synth - level) * (1f - exp(-dt * attack))

        if (!reducedMotion()) {
            time += dt * (speed + level * 1.15f)
        }
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        if (w <= 0f || h <= 0f) return

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && runtimeShader is RuntimeShader) {
            runtimeShader.setFloatUniform("iResolution", w, h)
            runtimeShader.setFloatUniform("iTime", time)
            runtimeShader.setFloatUniform("iLevel", level)
            runtimeShader.setFloatUniform("iEnergy", energy)
            runtimeShader.setFloatUniform("iScale", scale)
            runtimeShader.setFloatUniform("iDim", dim)
            shaderPaint.shader = runtimeShader
            canvas.drawRect(0f, 0f, w, h, shaderPaint)
            return
        }

        drawFallback(canvas, w, h)
    }

    private fun drawFallback(canvas: Canvas, w: Float, h: Float) {
        val cx = w * 0.5f
        val cy = h * 0.5f
        val r = min(w, h) * 0.38f * (scale + level * 0.045f)

        fallbackCorePaint.shader =
            RadialGradient(
                cx,
                cy,
                r,
                intArrayOf(
                    Color.argb(242, 46, 30, 62),
                    Color.argb(246, 26, 18, 40),
                    Color.argb(252, 18, 12, 30),
                ),
                floatArrayOf(0f, 0.62f, 1f),
                Shader.TileMode.CLAMP,
            )
        canvas.drawCircle(cx, cy, r, fallbackCorePaint)

        canvas.save()
        fallbackClip.reset()
        fallbackClip.addCircle(cx, cy, r, Path.Direction.CW)
        canvas.clipPath(fallbackClip)

        val alphaScale = (1f - dim * 0.65f)
        drawRibbon(
            canvas,
            cx,
            cy,
            r,
            time * 0.7f,
            Color.argb((195 * alphaScale).toInt(), 218, 108, 255),
            Color.argb((235 * alphaScale).toInt(), 255, 224, 248),
            r * 0.14f,
        )
        drawRibbon(
            canvas,
            cx,
            cy,
            r,
            -time * 0.85f + 2.1f,
            Color.argb((185 * alphaScale).toInt(), 64, 232, 240),
            Color.argb((225 * alphaScale).toInt(), 214, 255, 255),
            r * 0.11f,
        )
        drawRibbon(
            canvas,
            cx,
            cy,
            r,
            time * 0.55f + 4.0f,
            Color.argb((155 * alphaScale).toInt(), 255, 198, 118),
            Color.argb((190 * alphaScale).toInt(), 152, 248, 134),
            r * 0.09f,
        )
        canvas.restore()

        val rimColors =
            intArrayOf(
                Color.argb((240 * alphaScale).toInt(), 58, 242, 214),
                Color.argb((240 * alphaScale).toInt(), 148, 248, 112),
                Color.argb((240 * alphaScale).toInt(), 255, 204, 120),
                Color.argb((240 * alphaScale).toInt(), 224, 102, 246),
                Color.argb((240 * alphaScale).toInt(), 92, 114, 255),
                Color.argb((240 * alphaScale).toInt(), 58, 242, 214),
            )
        fallbackRimPaint.shader = SweepGradient(cx, cy, rimColors, null)
        fallbackRimPaint.strokeWidth = r * 0.06f
        fallbackRimPaint.maskFilter = BlurMaskFilter(r * 0.05f, BlurMaskFilter.Blur.NORMAL)
        canvas.drawCircle(cx, cy, r * 0.97f, fallbackRimPaint)
        fallbackRimPaint.maskFilter = null
        fallbackRimPaint.strokeWidth = r * 0.018f
        canvas.drawCircle(cx, cy, r * 0.985f, fallbackRimPaint)
    }

    private fun drawRibbon(
        canvas: Canvas,
        cx: Float,
        cy: Float,
        r: Float,
        phaseAngle: Float,
        glowColor: Int,
        ridgeColor: Int,
        width: Float,
    ) {
        val cosA = cos(phaseAngle)
        val sinA = sin(phaseAngle)
        fallbackCurve.reset()
        val steps = 36
        for (i in 0..steps) {
            val u = (i.toFloat() / steps) * 2.2f - 1.1f
            val v =
                0.34f * sin(u * PI.toFloat() * 1.15f + time * 1.1f) +
                    0.18f * cos(u * PI.toFloat() * 1.8f - time * 0.8f)
            val rx = (u * cosA - v * sinA) * r
            val ry = (u * sinA + v * cosA) * r
            if (i == 0) fallbackCurve.moveTo(cx + rx, cy + ry) else fallbackCurve.lineTo(cx + rx, cy + ry)
        }
        fallbackRibbonPaint.color = glowColor
        fallbackRibbonPaint.strokeWidth = width * 1.9f
        fallbackRibbonPaint.maskFilter = BlurMaskFilter(width * 1.1f, BlurMaskFilter.Blur.NORMAL)
        canvas.drawPath(fallbackCurve, fallbackRibbonPaint)

        fallbackRibbonPaint.color = ridgeColor
        fallbackRibbonPaint.strokeWidth = width * 0.24f
        fallbackRibbonPaint.maskFilter = BlurMaskFilter(width * 0.22f, BlurMaskFilter.Blur.NORMAL)
        canvas.drawPath(fallbackCurve, fallbackRibbonPaint)
        fallbackRibbonPaint.maskFilter = null
    }

    companion object {
        private const val ORB_AGSL = """
uniform float2 iResolution;
uniform float iTime;
uniform float iLevel;
uniform float iEnergy;
uniform float iScale;
uniform float iDim;

float3 spectral(float t) {
    float3 a = float3(0.54, 0.52, 0.58);
    float3 b = float3(0.46, 0.45, 0.42);
    float3 d = float3(0.00, 0.33, 0.67);
    return a + b * cos(6.2831853 * (t + d));
}

float2 rot2(float2 p, float a) {
    float c = cos(a);
    float s = sin(a);
    return float2(p.x * c - p.y * s, p.x * s + p.y * c);
}

half4 main(float2 fragCoord) {
    float minDim = min(iResolution.x, iResolution.y);
    float rad = minDim * 0.385 * (iScale + iLevel * 0.045);
    float2 p = (fragCoord - iResolution * 0.5) / rad;
    float r = length(p);
    if (r > 1.26) {
        return half4(0.0);
    }

    float aa = 1.6 / max(rad, 1.0);
    float inSphere = smoothstep(1.0 + aa, 1.0 - aa, r);
    float z = sqrt(max(0.0, 1.0 - min(dot(p, p), 1.0)));
    float fresnel = pow(max(0.0, 1.0 - z), 2.35);
    float rimSharp = pow(max(0.0, 1.0 - z), 5.6);

    float t = iTime * 0.62;
    float3 q = float3(p.x, p.y, z);
    q.xz = rot2(q.xz, t * 0.42);
    q.yz = rot2(q.yz, t * 0.29);

    float warpAmp = 0.25 + 0.11 * iLevel;
    float3 w = q + warpAmp * sin(q.yzx * 2.25 + float3(t * 0.85, -t * 0.72, t * 0.61));
    w = w + (0.11 + 0.05 * iLevel) * cos(w.zxy * 3.1 - float3(t * 0.54, t * 0.68, -t * 0.49));

    float sharp = 15.5 - 3.2 * iLevel;

    float d1 = w.y + 0.36 * sin(w.x * 2.35 + t * 0.82) + 0.22 * cos(w.z * 2.05 - t * 0.64);
    float ridge1 = exp(-abs(d1) * sharp);
    float veil1 = exp(-max(d1, 0.0) * 3.1) * smoothstep(-0.22, 0.05, d1);

    float2 bXY = rot2(w.xy, 1.08);
    float d2 = bXY.y - 0.34 * cos(bXY.x * 2.45 - t * 0.90) + 0.22 * sin(w.z * 2.25 + t * 0.71);
    float ridge2 = exp(-abs(d2) * (sharp + 1.0));
    float veil2 = exp(-max(-d2, 0.0) * 3.2) * smoothstep(-0.22, 0.05, -d2);

    float2 cXY = rot2(w.xy, -1.02);
    float d3 = cXY.x + 0.29 * sin(cXY.y * 2.30 + t * 0.66) - 0.24 * cos(w.z * 1.95 + t * 0.52);
    float ridge3 = exp(-abs(d3) * (sharp - 1.0));
    float veil3 = exp(-max(d3, 0.0) * 3.6) * smoothstep(-0.20, 0.05, d3);

    float ang = atan(p.y, p.x) / 6.2831853;
    float3 col1 = spectral(0.77 + 0.16 * sin(w.x * 1.4 + t * 0.32));
    float3 col2 = spectral(0.49 + 0.15 * cos(w.y * 1.5 - t * 0.28));
    float3 col3 = spectral(0.18 + 0.16 * sin(w.z * 1.6 + t * 0.24));
    float3 rimCol = spectral(ang + 0.15 * sin(ang * 12.56637 + t * 0.55) + t * 0.09);

    float3 interior = mix(
        float3(0.085, 0.060, 0.125),
        float3(0.205, 0.135, 0.220),
        smoothstep(0.0, 0.9, 1.0 - r * 0.65)
    );
    interior = interior * (0.82 + 0.18 * z);

    float3 ribbons =
        col1 * (veil1 * 0.56 + ridge1 * 1.12) +
        col2 * (veil2 * 0.50 + ridge2 * 1.08) +
        col3 * (veil3 * 0.34 + ridge3 * 0.72);

    float pinch = ridge1 * ridge2 + ridge2 * ridge3 + ridge1 * ridge3;
    float3 caustic = float3(1.0, 0.96, 1.0) * (
        0.44 * ridge1 + 0.42 * ridge2 + 0.28 * ridge3 + 1.45 * pinch
    );

    float edgeBoost = 0.68 + 0.52 * (ridge1 + ridge2 + ridge3);
    float3 rimLight =
        rimCol * (fresnel * 0.88 + rimSharp * 1.55 * edgeBoost) +
        float3(1.0, 0.98, 0.94) * rimSharp * 0.46;

    float gain = 0.84 + 0.36 * iEnergy + 0.34 * iLevel;
    float3 sphereCol = interior + (ribbons + caustic + rimLight) * gain;
    sphereCol = 1.0 - exp(-sphereCol * 1.18);

    float luma = dot(sphereCol, float3(0.299, 0.587, 0.114));
    sphereCol = mix(sphereCol, float3(luma) * 0.68, iDim * 0.75);

    float outerT = clamp((r - 1.0) / 0.22, 0.0, 1.0);
    float outerGlow = pow(max(0.0, 1.0 - outerT), 3.4) * (0.24 + 0.14 * iLevel) * (1.0 - iDim * 0.7);
    float3 outerCol = mix(rimCol, float3(0.75), 0.18) * outerGlow;

    float alpha = clamp(inSphere * (0.95 + 0.05 * fresnel) + (1.0 - inSphere) * outerGlow * 0.9, 0.0, 1.0);
    float3 finalRgb = mix(outerCol, sphereCol, inSphere);
    return half4(finalRgb * alpha, alpha);
}
"""
    }
}
