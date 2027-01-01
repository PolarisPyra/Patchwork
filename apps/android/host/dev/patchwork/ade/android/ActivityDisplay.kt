package dev.patchwork.ade.android

import android.app.Activity
import android.hardware.display.DisplayManager
import android.view.WindowInsets

/** The display hosting the activity. IME occlusion belongs to Drawer, not display geometry. */
internal class ActivityDisplay(private val activity: Activity) : DisplayManager.DisplayListener {
    private val manager = activity.getSystemService(DisplayManager::class.java)
    private var lastId: Int? = null
    private var last: FloatArray? = null

    fun start() {
        manager.registerDisplayListener(this, null)
        publish()
    }

    fun stop() {
        manager.unregisterDisplayListener(this)
    }

    override fun onDisplayChanged(displayId: Int) {
        if (activity.display?.displayId == displayId) publish()
    }

    override fun onDisplayAdded(displayId: Int) = publish()
    override fun onDisplayRemoved(displayId: Int) = publish()

    fun publish() {
        if (activity.isDestroyed) return
        val display = activity.display ?: return
        val metrics = activity.windowManager.maximumWindowMetrics
        val bounds = metrics.bounds
        val bars = metrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        val density = activity.resources.displayMetrics.density
        val mode = display.mode
        val peak = display.supportedModes.asSequence()
            .filter { it.physicalWidth == mode.physicalWidth && it.physicalHeight == mode.physicalHeight }
            .fold(display.refreshRate) { hz, item -> maxOf(hz, item.refreshRate) }
        val data = floatArrayOf(
            bounds.left / density, bounds.top / density, bounds.width() / density,
            bounds.height() / density, bars.left / density, bars.top / density,
            bars.right / density, bars.bottom / density, peak
        )
        if (lastId == display.displayId && data.contentEquals(last)) return
        lastId = display.displayId
        last = data
        Loom.sendSample(display.displayId.toLong(), Loom.DISPLAY_SAMPLE, null, data)
    }
}
