package dev.patchwork.ade.android

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentCallbacks2
import android.database.ContentObserver
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import android.graphics.Rect
import android.text.Selection
import android.text.Spannable
import android.text.SpannableString
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.util.Log
import android.view.MotionEvent
import android.view.View
import android.view.ViewTreeObserver
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.os.SystemClock
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.WindowInsets
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.Locale
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.regex.Pattern
import org.json.JSONException
import org.json.JSONObject

/**
 * The app's activity. The Rust guest builds the screen out of Android views through Loom; this
 * holds them, passes back presses and the app's comings and goings to it, and runs what only Kotlin
 * can: haptics, links, the clipboard, speech recognition, reading aloud, the file picker, the camera permission
 * and installing an update of the app.
 */
class PatchworkActivity : Activity() {
    private var backCallback: OnBackInvokedCallback? = null
    private var waitingScanner: Scanner? = null
    private var activeDialog: AlertDialog? = null
    private var showingMicPicker = false
    private var activeToast: Toast? = null
    /** Set while a touch that closed a text selection runs, so it reaches no view. */
    private var dismissingSelection = false
    private var activityResumed = false
    private var transitionScaleObserver: ContentObserver? = null
    private var observedSystemReducedMotion: Boolean? = null
    private var voiceFocusRequest: AudioFocusRequest? = null
    private var hasVoiceFocus = false
    private var noisyReceiverRegistered = false
    private var audioDeviceCallback: AudioDeviceCallback? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private var networkCallbackPrimed = false
    private var lastNetworkId: Long? = null
    private var lastNetworkTransport = 0
    /** Monotonic deadline until the start chime attack finishes, so ASR does not capture it. */
    private var startChimeUntilMs = 0L
    /** Prevents concurrent APK download/install sessions. */
    private val updating = AtomicBoolean(false)

    private val audioFocusListener =
        AudioManager.OnAudioFocusChangeListener { change ->
            when (change) {
                AudioManager.AUDIOFOCUS_LOSS,
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT,
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                    interruptVoice(clearCommunicationRoute = false)
                }
            }
        }

    private val noisyReceiver =
        object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (intent?.action != AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                    return
                }
                mainHandler.post {
                    if (isVoiceActive()) {
                        interruptVoice(clearCommunicationRoute = true)
                    } else {
                        clearCommunicationDevice()
                    }
                }
            }
        }

    private val hostDisplay by lazy { ActivityDisplay(this) }
    private val power by lazy { getSystemService(PowerManager::class.java) }
    private val thermalListener = PowerManager.OnThermalStatusChangedListener { status ->
        if (!isDestroyed) {
            val level = when {
                status >= PowerManager.THERMAL_STATUS_CRITICAL -> 3L
                status >= PowerManager.THERMAL_STATUS_SEVERE -> 2L
                status >= PowerManager.THERMAL_STATUS_LIGHT -> 1L
                else -> 0L
            }
            Loom.send(level, Loom.THERMAL, null, 0f, 0f)
        }
    }

    override fun onCreate(state: Bundle?) {
        // Before the first layout, so the window does not fit the status bar and then undo it.
        // That refit is the top bar jumping as the app opens.
        window.setDecorFitsSystemWindows(false)
        Loom.holdFirstFrame()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            splashScreen.setOnExitAnimationListener { it.remove() }
        }
        super.onCreate(state)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            overrideActivityTransition(OVERRIDE_TRANSITION_OPEN, 0, 0)
        } else {
            @Suppress("DEPRECATION")
            overridePendingTransition(0, 0)
        }
        setContentView(Loom.attach(this))
        holdFirstDraw()
        Loom.nativeStart(this, filesDir.absolutePath, dark(resources.configuration))
        Loom.declareCapabilities()
        hostDisplay.start()
        power.addThermalStatusListener(mainExecutor, thermalListener)
        registerAudioMonitors()
        registerNetworkMonitor()
        pendingPickToken = state?.getLong(PICK_TOKEN) ?: 0L
        handleInstallIntent(intent)
    }

    /**
     * Holds the activity's first draw until the Rust guest delivers its initial frame, so the
     * system splash hands off directly to the rendered screen instead of an empty black frame.
     */
    private fun holdFirstDraw() {
        val content = findViewById<View>(android.R.id.content) ?: return
        val deadline = SystemClock.uptimeMillis() + SPLASH_HOLD_MS
        val listener = object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (!Loom.hasDrawn() && SystemClock.uptimeMillis() < deadline) {
                    return false
                }
                content.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        }
        content.viewTreeObserver.addOnPreDrawListener(listener)
        content.postDelayed({
            if (!Loom.hasDrawn()) {
                content.invalidate()
            }
        }, SPLASH_HOLD_MS)
    }

    /**
     * A touch outside text with a selection closes the selection and its Copy toolbar, as in
     * other apps, and does nothing else. Android only does this when focus moves, and most of
     * Loom's views never take focus. The toolbar and handles are their own windows, so touches
     * on them never come here.
     */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            dismissingSelection = dismissSelectionOutside(event)
        }
        if (dismissingSelection) {
            val action = event.actionMasked
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                dismissingSelection = false
            }
            return true
        }
        return super.dispatchTouchEvent(event)
    }

    /**
     * Closes the selection in the focused text when `event` lands outside it. A field keeps its
     * focus and keyboard, its cursor at the selection's end; read-only text lets go of both.
     */
    private fun dismissSelectionOutside(event: MotionEvent): Boolean {
        val text = currentFocus as? TextView ?: return false
        if (!text.hasSelection()) {
            return false
        }
        val bounds = Rect()
        if (text.getGlobalVisibleRect(bounds) &&
            bounds.contains(event.rawX.toInt(), event.rawY.toInt())
        ) {
            return false
        }
        val spannable = text.text as? Spannable ?: return false
        if (text is EditText) {
            Selection.setSelection(spannable, text.selectionEnd)
        } else {
            Selection.removeSelection(spannable)
            text.clearFocus()
        }
        return true
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        hostDisplay.publish()
        Loom.send(0, Loom.APPEARANCE, null, if (dark(config)) 1f else 0f, 0f)
    }

    override fun onStart() {
        super.onStart()
        Loom.send(0, Loom.BACKGROUND, null, 0f, 0f)
    }

    override fun onResume() {
        super.onResume()
        activityResumed = true
        updateScreenGuard()
        Loom.send(0, Loom.RESUME, null, 0f, 0f)
        updateSystemReducedMotion()
        if (transitionScaleObserver == null) {
            val observer = object : ContentObserver(mainHandler) {
                override fun onChange(selfChange: Boolean) {
                    updateSystemReducedMotion()
                }
            }
            contentResolver.registerContentObserver(
                Settings.Global.getUriFor(Settings.Global.TRANSITION_ANIMATION_SCALE),
                false,
                observer,
            )
            transitionScaleObserver = observer
        }
    }

    private fun updateSystemReducedMotion() {
        val reduced = animationScales()[1] == 0f
        Loom.setSystemReducedMotion(reduced)
        if (observedSystemReducedMotion != reduced) {
            observedSystemReducedMotion = reduced
            Loom.send(0, Loom.REDUCED_MOTION, null, if (reduced) 1f else 0f, 0f)
        }
    }

    override fun onPause() {
        super.onPause()
        activityResumed = false
        transitionScaleObserver?.let(contentResolver::unregisterContentObserver)
        transitionScaleObserver = null
        setKeepScreenOn(false)
        if (!listenWhenAllowed && isVoiceActive()) {
            interruptVoice(clearCommunicationRoute = false)
        }
        Loom.send(0, Loom.PAUSE, null, 0f, 0f)
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) {
            Loom.send(0, Loom.BACKGROUND, null, 1f, 0f)
        }
    }

    /** Runs what the guest asked for, on the UI thread. */
    fun call(method: String, arg: String?) {
        when (method) {
            "notification_settings" -> ChatNotifications.configure(this)
            "chat_notification" -> if (!activityResumed && arg != null) ChatNotifications.show(this, arg)
            "reduce_motion" -> Loom.setPreferenceReducedMotion(arg == "1")
            "haptic" -> haptic(parse(arg))
            "open_url" ->
                try {
                    startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(arg)))
                } catch (failed: RuntimeException) {
                    Log.w("Patchwork", "the link did not open", failed)
                }
            "copy" -> {
                val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager?
                clipboard?.setPrimaryClip(ClipData.newPlainText("Patchwork", arg))
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
                    Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show()
                }
            }
            "speech_start" -> {
                val (id, holding) = parseSpeechStart(arg)
                speechStart(id, holding)
            }
            "speech_stop" -> speechStop(parseLong(arg))
            "speech_cancel" -> speechCancel(parseLong(arg))
            "speak" -> speak(arg)
            "speak_chunk" -> speakChunk(arg)
            "speak_done" -> speakDone()
            "speak_stop" -> speakStop()
            "offline_recognition" -> offlineRecognition = arg == "1"
            "speech_pause" -> speechPause = (arg?.toLongOrNull() ?: 0L).coerceIn(0L, 5000L)
            "speech_rate" -> speechRate = (arg?.toIntOrNull() ?: 100).coerceIn(50, 200) / 100f
            "speech_volume" -> speechVolume = (arg?.toIntOrNull() ?: 100).coerceIn(0, 100) / 100f
            "speak_warm" -> warmVoice()
            "mic_picker" -> showMicPicker(arg?.getOrNull(0) == '1', arg?.getOrNull(1) != '0')
            "voice_chime" -> {
                if (arg == "start") {
                    startChimeUntilMs = SystemClock.uptimeMillis() + START_CHIME_GUARD_MS
                }
                VoiceChime.play(arg)
            }
            "mic_release" -> releaseMic()
            "pick_files" -> pickFiles(arg?.toLongOrNull() ?: 0L)
            "install_update" -> installUpdate(arg)
            "keyboard_hide" -> {
                val visible =
                    window.decorView.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true
                window.insetsController?.hide(WindowInsets.Type.ime())
                if (!visible) {
                    currentFocus?.clearFocus()
                }
            }
            "back_enabled" -> setBackEnabled("1" == arg)
            "bars" -> bars(arg)
            "popup_menu" -> showPopupMenu(arg)
            "popup_confirm" -> showPopupConfirm(arg)
            "popup_dismiss" -> dismissPopup()
            "toast" -> showToast(arg)
            "camera_settings" ->
                startActivity(
                    Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package", packageName, null),
                    )
                )
            else -> Log.w("Patchwork", "unknown call $method")
        }
    }

    /** Colors the status and navigation bars: "color,dark" with the color as ARGB. */
    private fun bars(arg: String?) {
        val parts = Pattern.compile(",").split(arg ?: return)
        if (parts.size < 2) {
            return
        }
        val color: Int
        try {
            color = java.lang.Long.parseLong(parts[0]).toInt()
        } catch (bad: NumberFormatException) {
            return
        }
        val darkBars = "1" == parts[1]
        val window = this.window
        // The app draws behind transparent bars; the window behind the content carries the app's
        // background so the strips above and below it match the screen.
        window.decorView.setBackgroundColor(color)
        @Suppress("DEPRECATION")
        window.statusBarColor = Color.TRANSPARENT
        @Suppress("DEPRECATION")
        window.navigationBarColor = Color.TRANSPARENT
        window.isStatusBarContrastEnforced = false
        window.isNavigationBarContrastEnforced = false
        val controller = window.insetsController
        if (controller != null) {
            val light =
                WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            controller.setSystemBarsAppearance(if (darkBars) 0 else light, light)
        }
    }

    private fun dialogTheme(dark: Boolean): Int =
        if (dark) {
            android.R.style.Theme_DeviceDefault_Dialog_Alert
        } else {
            android.R.style.Theme_DeviceDefault_Light_Dialog_Alert
        }

    private fun dismissPopup() {
        activeDialog?.dismiss()
        activeDialog = null
        showingMicPicker = false
    }

    private fun showToast(arg: String?) {
        val words = arg ?: return
        if (words.isEmpty()) return
        activeToast?.cancel()
        val toast = Toast.makeText(this, words, Toast.LENGTH_SHORT)
        activeToast = toast
        toast.show()
    }

    /** Asks which microphone a call listens with: the phone's own or a connected headset. */
    private fun showMicPicker(holding: Boolean, speaking: Boolean) {
        if (isFinishing || isDestroyed) return
        val audio = getSystemService(Context.AUDIO_SERVICE) as AudioManager? ?: return
        val choosable = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
        val devices: List<AudioDeviceInfo> =
            if (choosable) {
                audio.availableCommunicationDevices.filter { it.type in HEADSET_TYPES }
            } else {
                emptyList()
            }
        val current = if (choosable) audio.communicationDevice?.id else null
        val labels =
            arrayOf<CharSequence>("Phone microphone") + devices.map { micName(it) }
        val checked = devices.indexOfFirst { it.id == current } + 1
        val pad = Math.round(HOLD_PAD_DP * resources.displayMetrics.density)
        val hold =
            CheckBox(this).apply {
                text = "Hold to record"
                isChecked = holding
                setPadding(paddingLeft, pad, pad, pad)
                setOnCheckedChangeListener { _, on -> speech(SPEECH_HOLD, null, if (on) 1f else 0f) }
            }
        val speak =
            CheckBox(this).apply {
                text = "Speak replies"
                isChecked = speaking
                setPadding(paddingLeft, 0, pad, pad)
                setOnCheckedChangeListener { _, on -> speech(SPEECH_SPEAK, null, if (on) 1f else 0f) }
            }
        val holdRow =
            LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(pad, 0, pad, 0)
                addView(hold)
                addView(speak)
            }
        dismissPopup()
        val dialog =
            AlertDialog.Builder(this, dialogTheme(dark(resources.configuration)))
                .setTitle("Microphone")
                .setView(holdRow)
                .setSingleChoiceItems(labels, checked) { picked, which ->
                    if (choosable) {
                        if (which == 0) {
                            audio.clearCommunicationDevice()
                        } else {
                            audio.setCommunicationDevice(devices[which - 1])
                        }
                    }
                    picked.dismiss()
                }
                .create()
        dialog.setOnDismissListener {
            if (activeDialog === dialog) {
                activeDialog = null
                showingMicPicker = false
            }
        }
        activeDialog = dialog
        showingMicPicker = true
        dialog.show()
    }

    /** Hands the microphone back to the phone's own once a call ends. */
    private fun releaseMic() {
        clearCommunicationDevice()
        abandonVoiceAudioFocusIfIdle()
    }

    private fun clearCommunicationDevice() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            (getSystemService(Context.AUDIO_SERVICE) as AudioManager?)?.clearCommunicationDevice()
        }
    }

    private fun voiceAudioAttributes(): AudioAttributes =
        AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANT)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
            .build()

    private fun isVoiceActive(): Boolean =
        listeningActive ||
            pendingListen != null ||
            activeListenId != 0L ||
            recognizerListenId != 0L ||
            streamSpeaking ||
            streamClosed ||
            activeUtterance != null ||
            pendingChunks.isNotEmpty()

    private fun requestVoiceAudioFocus(): Boolean {
        if (hasVoiceFocus) {
            return true
        }
        val audio = getSystemService(Context.AUDIO_SERVICE) as AudioManager? ?: return true
        val request =
            voiceFocusRequest
                ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)
                    .setAudioAttributes(voiceAudioAttributes())
                    .setOnAudioFocusChangeListener(audioFocusListener, mainHandler)
                    .setWillPauseWhenDucked(true)
                    .build()
                    .also { voiceFocusRequest = it }
        val granted = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        hasVoiceFocus = granted
        return granted
    }

    private fun abandonVoiceAudioFocus() {
        val request = voiceFocusRequest ?: return
        if (!hasVoiceFocus) {
            return
        }
        hasVoiceFocus = false
        (getSystemService(Context.AUDIO_SERVICE) as AudioManager?)?.abandonAudioFocusRequest(request)
    }

    private fun abandonVoiceAudioFocusIfIdle() {
        if (!isVoiceActive()) {
            abandonVoiceAudioFocus()
        }
    }

    private fun interruptVoice(clearCommunicationRoute: Boolean) {
        val hadVoice = isVoiceActive()
        pendingListen?.let { mainHandler.removeCallbacks(it) }
        pendingListen = null
        listenWhenAllowed = false
        listeningActive = false
        activeListenId = 0L
        recognizerListenId = 0L
        busyRetries = 0
        recognizer?.cancel()

        cancelSpeechStartWatchdog()
        pendingChunks.clear()
        streamClosed = false
        streamSpeaking = false
        activeUtterance = null
        activeSession += 1
        pieceWords.clear()
        voice?.stop()

        Loom.voiceLevel(0f)
        if (clearCommunicationRoute) {
            clearCommunicationDevice()
        }
        abandonVoiceAudioFocus()
        if (hadVoice) {
            speech(SPEECH_INTERRUPTED, null, 0f)
        }
    }

    @Suppress("DEPRECATION") // Two-arg registerReceiver is required on API 30-32.
    private fun registerAudioMonitors() {
        val noisyFilter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(noisyReceiver, noisyFilter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(noisyReceiver, noisyFilter)
        }
        noisyReceiverRegistered = true

        val audio = getSystemService(Context.AUDIO_SERVICE) as AudioManager? ?: return
        val callback =
            object : AudioDeviceCallback() {
                override fun onAudioDevicesAdded(addedDevices: Array<AudioDeviceInfo>) {
                    handleAudioDevicesChanged(addedDevices, removed = false)
                }

                override fun onAudioDevicesRemoved(removedDevices: Array<AudioDeviceInfo>) {
                    handleAudioDevicesChanged(removedDevices, removed = true)
                }
            }
        audio.registerAudioDeviceCallback(callback, mainHandler)
        audioDeviceCallback = callback
    }

    private fun networkTransportMask(caps: NetworkCapabilities?): Int {
        if (caps == null) return 0
        var mask = 0
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) mask = mask or 1
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)) mask = mask or 2
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) mask = mask or 4
        if (caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)) mask = mask or 8
        return mask
    }

    private fun registerNetworkMonitor() {
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager? ?: return
        val initial = cm.activeNetwork
        lastNetworkId = initial?.networkHandle
        lastNetworkTransport = networkTransportMask(initial?.let { cm.getNetworkCapabilities(it) })
        networkCallbackPrimed = initial == null
        val callback =
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    mainHandler.post {
                        val handle = network.networkHandle
                        val transport = networkTransportMask(cm.getNetworkCapabilities(network))
                        val changed =
                            networkCallbackPrimed &&
                                (lastNetworkId != handle || lastNetworkTransport != transport)
                        lastNetworkId = handle
                        lastNetworkTransport = transport
                        if (!networkCallbackPrimed) {
                            networkCallbackPrimed = true
                        } else if (changed) {
                            Loom.send(0, Loom.NETWORK_CHANGED, null, 1f, 0f)
                        }
                    }
                }

                override fun onCapabilitiesChanged(
                    network: Network,
                    caps: NetworkCapabilities,
                ) {
                    mainHandler.post {
                        val handle = network.networkHandle
                        val transport = networkTransportMask(caps)
                        val changed =
                            networkCallbackPrimed &&
                                (lastNetworkId != handle || lastNetworkTransport != transport)
                        lastNetworkId = handle
                        lastNetworkTransport = transport
                        if (!networkCallbackPrimed) {
                            networkCallbackPrimed = true
                        } else if (changed) {
                            Loom.send(0, Loom.NETWORK_CHANGED, null, 1f, 0f)
                        }
                    }
                }

                override fun onLost(network: Network) {
                    mainHandler.post {
                        networkCallbackPrimed = true
                        val active = cm.activeNetwork
                        if (active == null) {
                            lastNetworkId = null
                            lastNetworkTransport = 0
                            Loom.send(0, Loom.NETWORK_CHANGED, null, 0f, 0f)
                        } else if (active.networkHandle != lastNetworkId) {
                            lastNetworkId = active.networkHandle
                            lastNetworkTransport =
                                networkTransportMask(cm.getNetworkCapabilities(active))
                            Loom.send(0, Loom.NETWORK_CHANGED, null, 1f, 0f)
                        }
                    }
                }
            }
        try {
            cm.registerDefaultNetworkCallback(callback)
            networkCallback = callback
        } catch (failed: RuntimeException) {
            Log.w("Patchwork", "could not monitor network changes", failed)
        }
    }

    private fun unregisterNetworkMonitor() {
        val callback = networkCallback ?: return
        networkCallback = null
        networkCallbackPrimed = false
        try {
            (getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager?)
                ?.unregisterNetworkCallback(callback)
        } catch (_: RuntimeException) {
            // Already unregistered.
        }
    }

    private fun unregisterAudioMonitors() {
        if (noisyReceiverRegistered) {
            noisyReceiverRegistered = false
            try {
                unregisterReceiver(noisyReceiver)
            } catch (_: IllegalArgumentException) {
                // Already unregistered.
            }
        }
        val callback = audioDeviceCallback
        if (callback != null) {
            audioDeviceCallback = null
            (getSystemService(Context.AUDIO_SERVICE) as AudioManager?)
                ?.unregisterAudioDeviceCallback(callback)
        }
    }

    private fun handleAudioDevicesChanged(devices: Array<AudioDeviceInfo>, removed: Boolean) {
        if (removed && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val audio = getSystemService(Context.AUDIO_SERVICE) as AudioManager?
            val currentId = audio?.communicationDevice?.id
            if (currentId != null && devices.any { it.id == currentId }) {
                audio.clearCommunicationDevice()
            }
        }
        if (showingMicPicker && devices.any { it.type in HEADSET_TYPES }) {
            dismissPopup()
        }
    }

    private fun micName(device: AudioDeviceInfo): String {
        val name = device.productName?.toString()?.trim().orEmpty()
        if (name.isNotEmpty() && name != Build.MODEL) {
            return name
        }
        return when (device.type) {
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLE_HEADSET -> "Bluetooth headset"
            AudioDeviceInfo.TYPE_USB_HEADSET -> "USB headset"
            else -> "Wired headset"
        }
    }

    private fun showPopupMenu(arg: String?) {
        if (arg == null || isFinishing || isDestroyed) return
        val json =
            try {
                JSONObject(arg)
            } catch (bad: JSONException) {
                Log.w("Patchwork", "bad popup_menu payload", bad)
                return
            }
        val seq = json.optLong("seq", 0L)
        val dark = json.optBoolean("dark", dark(resources.configuration))
        val dangerColor = json.optLong("dangerColor", 0L).toInt()
        val title = json.optString("title", "")
        val rawItems = json.optJSONArray("items") ?: return
        val labels = Array<CharSequence>(rawItems.length()) { index ->
            val item = rawItems.optJSONObject(index)
            val label = item?.optString("label", "") ?: ""
            if (item?.optBoolean("danger", false) == true && dangerColor != 0) {
                SpannableString(label).apply {
                    setSpan(
                        ForegroundColorSpan(dangerColor),
                        0,
                        length,
                        Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
                    )
                }
            } else {
                label
            }
        }
        dismissPopup()
        var answered = false
        val builder = AlertDialog.Builder(this, dialogTheme(dark))
        if (title.isNotEmpty()) {
            builder.setTitle(title)
        }
        builder.setItems(labels) { _, which ->
            answered = true
            Loom.send(seq, Loom.POPUP, null, which.toFloat(), 0f)
        }
        val dialog = builder.create()
        dialog.setOnDismissListener {
            if (activeDialog === dialog) {
                activeDialog = null
            }
            if (!answered) {
                Loom.send(seq, Loom.POPUP, null, -1f, 0f)
            }
        }
        activeDialog = dialog
        dialog.show()
    }

    private fun showPopupConfirm(arg: String?) {
        if (arg == null || isFinishing || isDestroyed) return
        val json =
            try {
                JSONObject(arg)
            } catch (bad: JSONException) {
                Log.w("Patchwork", "bad popup_confirm payload", bad)
                return
            }
        val seq = json.optLong("seq", 0L)
        val dark = json.optBoolean("dark", dark(resources.configuration))
        val dangerColor = json.optLong("dangerColor", 0L).toInt()
        val title = json.optString("title", "")
        val message = json.optString("message", "")
        val confirm = json.optString("confirm", "OK")
        val cancel = json.optString("cancel", "Cancel")
        val danger = json.optBoolean("danger", false)
        dismissPopup()
        var answered = false
        val builder = AlertDialog.Builder(this, dialogTheme(dark))
        if (title.isNotEmpty()) {
            builder.setTitle(title)
        }
        if (message.isNotEmpty()) {
            builder.setMessage(message)
        }
        builder.setPositiveButton(confirm) { _, _ ->
            answered = true
            Loom.send(seq, Loom.POPUP, null, 0f, 0f)
        }
        builder.setNegativeButton(cancel) { _, _ ->
            answered = true
            Loom.send(seq, Loom.POPUP, null, -1f, 0f)
        }
        val dialog = builder.create()
        dialog.setOnDismissListener {
            if (activeDialog === dialog) {
                activeDialog = null
            }
            if (!answered) {
                Loom.send(seq, Loom.POPUP, null, -1f, 0f)
            }
        }
        activeDialog = dialog
        dialog.show()
        if (danger && dangerColor != 0) {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE)?.setTextColor(dangerColor)
        }
    }

    /** Sends the back gesture to the guest while it has somewhere to go back to. */
    fun setBackEnabled(enabled: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            backWanted = enabled
            return
        }
        val dispatcher = onBackInvokedDispatcher
        val current = backCallback
        if (enabled && current == null) {
            val callback =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    followingBack()
                } else {
                    OnBackInvokedCallback { Loom.send(0, Loom.BACK, null, 0f, 0f) }
                }
            backCallback = callback
            dispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                callback,
            )
        } else if (!enabled && current != null) {
            dispatcher.unregisterOnBackInvokedCallback(current)
            backCallback = null
        }
    }

    private var backWanted = false

    private fun followingBack(): OnBackInvokedCallback {
        return object : OnBackAnimationCallback {
            private var following = false

            override fun onBackStarted(event: BackEvent) {
                following = Loom.drawer?.backStarted() == true
            }

            override fun onBackProgressed(event: BackEvent) {
                if (following) {
                    Loom.drawer?.backProgressed(event.progress)
                }
            }

            override fun onBackInvoked() {
                val moved = following && Loom.drawer?.backInvoked() == true
                following = false
                if (!moved) {
                    Loom.send(0, Loom.BACK, null, 0f, 0f)
                }
            }

            override fun onBackCancelled() {
                if (following) {
                    Loom.drawer?.backCancelled()
                }
                following = false
            }
        }
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
    override fun onBackPressed() {
        if (backWanted) {
            Loom.send(0, Loom.BACK, null, 0f, 0f)
            return
        }
        super.onBackPressed()
    }

    /** Asks for the camera for the scanner, which starts once it is allowed. */
    fun askCamera(scanner: Scanner?) {
        waitingScanner = scanner
        requestPermissions(arrayOf(Manifest.permission.CAMERA), ASK_CAMERA)
    }

    /** Plays the haptic numbered `kind`, in the order of the app's haptic kinds. */
    fun haptic(kind: Int) {
        val effect = VibrationEffect.createPredefined(hapticEffect(kind))
        val vibrator = vibrator() ?: return
        if (!vibrator.hasVibrator()) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_MEDIA))
        } else {
            vibrator.vibrate(effect)
        }
    }

    private fun vibrator(): Vibrator? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            getSystemService(VibratorManager::class.java)?.defaultVibrator
        } else {
            getSystemService(Vibrator::class.java)
        }

    /** The system's animator duration scale and transition animation scale. */
    fun animationScales(): FloatArray {
        val resolver = contentResolver
        return floatArrayOf(
            Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f),
            Settings.Global.getFloat(resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, 1f),
        )
    }

    // Speech and files.

    private var recognizer: SpeechRecognizer? = null
    private var recognizerOnDevice = false
    private var preferOnDevice = true
    private var offlineRecognition = false
    private var listeningActive = false
    private var activeListenId = 0L
    private var recognizerListenId = 0L
    private var busyRetries = 0
    private val mainHandler = Handler(Looper.getMainLooper())
    private var pendingListen: Runnable? = null
    private var voice: TextToSpeech? = null
    private var voiceReady = false
    private var speechPause = 0L
    private var speechRate = 1f
    private var speechVolume = 1f
    private var voiceLanguage: String? = null
    private val pendingChunks = ArrayDeque<String>()
    private var streamClosed = false
    private var streamSpeaking = false
    /** The recognizer's last level, when it last changed, and whether the microphone seems silent. */
    private var lastRms = Float.NaN
    private var rmsSince = 0L
    private var micSilent = false
    private var activeSession = 0
    // Each piece being read aloud, by utterance id, so its words can be named as they are read.
    private val pieceWords = ConcurrentHashMap<String, String>()
    private var sessionPieces = 0
    private var activeUtterance: String? = null
    private var speechStartWatchdog: Runnable? = null
    private var listenWhenAllowed = false
    /** Whether the recognizer listens for a held microphone, through pauses. */
    private var listenHolding = false

    internal fun updateScreenGuard() {
        setKeepScreenOn(activityResumed && Loom.screenGuards > 0)
    }

    private fun setKeepScreenOn(on: Boolean) {
        if (on) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putLong(PICK_TOKEN, pendingPickToken)
        super.onSaveInstanceState(outState)
    }

    /** Token of the chat that launched the currently open file picker. */
    private var pendingPickToken: Long = 0L

    /** Opens the system's file picker for any number of files of any kind. */
    fun pickFiles(token: Long) {
        runOnUiThread {
            pendingPickToken = token
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            intent.addCategory(Intent.CATEGORY_OPENABLE)
            intent.setType("*/*")
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            startActivityForResult(intent, PICK_FILES)
        }
    }

    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        super.onActivityResult(request, result, data)
        if (request != PICK_FILES) return
        val pickToken = pendingPickToken
        pendingPickToken = 0L
        if (result != RESULT_OK || data == null || pickToken == 0L) return
        val picked = ArrayList<Uri>()
        val clip = data.clipData
        val single = data.data
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                clip.getItemAt(i).uri?.let(picked::add)
            }
        } else if (single != null) {
            picked.add(single)
        }
        val resolver = contentResolver
        // Reading a large file takes a while, so it happens off the UI thread.
        Thread(
                reader@{
                    for (uri in picked) {
                        val name = nameOf(resolver, uri)
                        val bytes = read(resolver, uri)
                        try {
                            nativeFile(pickToken, name, bytes)
                        } catch (notYet: UnsatisfiedLinkError) {
                            return@reader
                        }
                    }
                },
                "Patchwork file reader",
            )
            .start()
    }

    // Updates.

    /**
     * Downloads the APK described by `spec` (`<sha256>\n<https-url>`), verifies its SHA-256
     * digest and size cap, and hands it to Android's installer, which asks the person to allow it
     * and replaces this app with it.
     */
    fun installUpdate(spec: String?) {
        val parts = spec?.split('\n', limit = 2)
        val expectedHex = parts?.getOrNull(0)?.trim().orEmpty()
        val url = parts?.getOrNull(1)?.trim().orEmpty()
        val expectedDigest = decodeSha256Hex(expectedHex)
        if (expectedDigest == null || !url.startsWith("https://")) {
            reportInstall(
                INSTALL_FAILED,
                "The update could not be verified. Check for updates and try again.",
                0f,
            )
            return
        }
        if (!updating.compareAndSet(false, true)) {
            return
        }
        Thread({ download(url, expectedDigest) }, "Patchwork updater").start()
    }

    /** installUpdate's work, off the UI thread. */
    private fun download(url: String, expectedDigest: ByteArray) {
        val installer = packageManager.packageInstaller
        var session: PackageInstaller.Session? = null
        var connection: HttpURLConnection? = null
        var failureMessage =
            "The update could not be downloaded. Check your connection and try again."
        try {
            connection = URL(url).openConnection() as HttpURLConnection
            connection.connectTimeout = 15_000
            connection.readTimeout = 30_000
            val status = connection.responseCode
            if (status != HttpURLConnection.HTTP_OK) {
                throw IOException("The download failed (HTTP $status).")
            }
            val length = connection.contentLengthLong
            if (length > MAX_APK_BYTES) {
                failureMessage = "The update download exceeded the maximum allowed size."
                throw IOException("APK content-length $length exceeds $MAX_APK_BYTES")
            }

            val params =
                PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            params.setAppPackageName(packageName)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                params.setRequireUserAction(
                    PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED
                )
            }
            if (length > 0) {
                params.setSize(length)
            }
            val id = installer.createSession(params)
            session = installer.openSession(id)

            val hasher = MessageDigest.getInstance("SHA-256")
            connection.inputStream.use { input ->
                session.openWrite("patchwork.apk", 0, length).use { out ->
                    val chunk = ByteArray(64 * 1024)
                    var done = 0L
                    var shown = -1
                    var n: Int
                    while (input.read(chunk).also { n = it } != -1) {
                        done += n
                        if (done > MAX_APK_BYTES) {
                            failureMessage =
                                "The update download exceeded the maximum allowed size."
                            throw IOException("APK stream exceeded $MAX_APK_BYTES bytes")
                        }
                        hasher.update(chunk, 0, n)
                        out.write(chunk, 0, n)
                        // One report a percent, not one a chunk.
                        val percent = if (length > 0) (done * 100 / length).toInt() else -1
                        if (percent != shown) {
                            shown = percent
                            reportInstall(
                                INSTALL_DOWNLOADING,
                                null,
                                if (length > 0) percent / 100f else -1f,
                            )
                        }
                    }
                    session.fsync(out)
                }
            }

            if (!MessageDigest.isEqual(hasher.digest(), expectedDigest)) {
                failureMessage = "The update download failed integrity verification."
                throw IOException("APK SHA-256 digest mismatch")
            }

            reportInstall(INSTALL_INSTALLING, null, 0f)
            val answer = Intent(this, PatchworkActivity::class.java).setAction(INSTALLED)
            val pending =
                PendingIntent.getActivity(
                    this,
                    id,
                    answer,
                    PendingIntent.FLAG_UPDATE_CURRENT or MUTABLE,
                )
            session.commit(pending.intentSender)
            session.close()
            session = null
        } catch (failure: Exception) {
            session?.abandon()
            Log.w("Patchwork", "the update download failed", failure)
            reportInstall(INSTALL_FAILED, failureMessage, 0f)
        } finally {
            connection?.disconnect()
            updating.set(false)
        }
    }

    /** The installer's answer: it needs the person to allow the install, or it is done. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleInstallIntent(intent)
    }

    @Suppress("DEPRECATION") // getParcelableExtra(String, Class) is API 33; min is 30.
    private fun handleInstallIntent(intent: Intent?) {
        if (intent == null || INSTALLED != intent.action) {
            return
        }
        // Consume the action so an activity recreation does not replay the installer callback.
        intent.action = null
        val status =
            intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                if (confirm != null) {
                    startActivity(confirm)
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {
                // Android replaces the app, which ends this process.
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> reportInstall(INSTALL_CANCELLED, null, 0f)
            else -> {
                val why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
                Log.w("Patchwork", "the update did not install: $why")
                reportInstall(
                    INSTALL_FAILED,
                    "Android did not install the update. Try again.",
                    0f,
                )
            }
        }
    }

    /** Starts listening; `holding` waits through pauses, as the person holds the microphone. */
    fun speechStart(id: Long = 0L, holding: Boolean = false) {
        runOnUiThread {
            activeListenId = id
            listenHolding = holding
            pendingListen?.let { mainHandler.removeCallbacks(it) }
            pendingListen = null
            if (
                checkSelfPermission(Manifest.permission.RECORD_AUDIO) !=
                    PackageManager.PERMISSION_GRANTED
            ) {
                listenWhenAllowed = true
                requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), ASK_MICROPHONE)
                return@runOnUiThread
            }
            busyRetries = 0
            val waitMs = startChimeUntilMs - SystemClock.uptimeMillis()
            if (waitMs > 0L) {
                val delayed = Runnable {
                    pendingListen = null
                    if (activeListenId == id) {
                        listen(id)
                    }
                }
                pendingListen = delayed
                mainHandler.postDelayed(delayed, waitMs)
                return@runOnUiThread
            }
            listen(id)
        }
    }

    fun speechStop(id: Long = 0L) {
        runOnUiThread {
            if (id != 0L && activeListenId != id && recognizerListenId != id) {
                return@runOnUiThread
            }
            pendingListen?.let { mainHandler.removeCallbacks(it) }
            pendingListen = null
            listenWhenAllowed = false
            // Letting go of a held microphone still needs to hear that nothing was said.
            listeningActive = listenHolding && listeningActive
            Loom.voiceLevel(0f)
            recognizer?.stopListening()
        }
    }

    fun speechCancel(id: Long = 0L) {
        runOnUiThread {
            if (id != 0L && activeListenId != id && recognizerListenId != id) {
                return@runOnUiThread
            }
            pendingListen?.let { mainHandler.removeCallbacks(it) }
            pendingListen = null
            listenWhenAllowed = false
            listeningActive = false
            if (id == 0L || activeListenId == id) {
                activeListenId = 0L
            }
            if (id == 0L || recognizerListenId == id) {
                recognizerListenId = 0L
            }
            Loom.voiceLevel(0f)
            recognizer?.cancel()
            abandonVoiceAudioFocusIfIdle()
        }
    }

    override fun onRequestPermissionsResult(
        request: Int,
        permissions: Array<String>,
        results: IntArray,
    ) {
        super.onRequestPermissionsResult(request, permissions, results)
        if (request == ASK_CAMERA) {
            val scanner = waitingScanner
            waitingScanner = null
            val granted = results.isNotEmpty() && results[0] == PackageManager.PERMISSION_GRANTED
            if (scanner != null && granted) {
                scanner.start()
            } else if (scanner != null) {
                scanner.refuse()
            }
            return
        }
        if (request != ASK_MICROPHONE) {
            return
        }
        val allowed = results.isNotEmpty() && results[0] == PackageManager.PERMISSION_GRANTED
        if (!listenWhenAllowed) {
            return
        }
        listenWhenAllowed = false
        val id = activeListenId
        if (id == 0L) {
            return
        }
        if (allowed) {
            listen(id)
        } else {
            activeListenId = 0L
            speech(SPEECH_ERROR, null, REFUSED.toFloat(), id)
        }
    }

    private fun listen(id: Long) {
        if (id != activeListenId) {
            return
        }
        if (!requestVoiceAudioFocus()) {
            if (activeListenId == id) {
                activeListenId = 0L
            }
            speech(SPEECH_ERROR, null, SpeechRecognizer.ERROR_AUDIO.toFloat(), id)
            return
        }
        val canOnDevice =
            (offlineRecognition || preferOnDevice) &&
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                SpeechRecognizer.isOnDeviceRecognitionAvailable(this)
        val canDefault = !offlineRecognition && SpeechRecognizer.isRecognitionAvailable(this)
        if (!canOnDevice && !canDefault) {
            if (activeListenId == id) {
                activeListenId = 0L
            }
            abandonVoiceAudioFocusIfIdle()
            speech(SPEECH_ERROR, null, NO_RECOGNIZER.toFloat(), id)
            return
        }
        var current = recognizer
        if (current != null && recognizerOnDevice != canOnDevice) {
            current.destroy()
            recognizer = null
            current = null
        }
        if (current == null) {
            current =
                try {
                    if (canOnDevice) {
                        SpeechRecognizer.createOnDeviceSpeechRecognizer(this)
                    } else {
                        SpeechRecognizer.createSpeechRecognizer(this)
                    }
                } catch (failed: RuntimeException) {
                    if (canOnDevice && canDefault) {
                        preferOnDevice = false
                        listen(id)
                        return
                    }
                    if (activeListenId == id) {
                        activeListenId = 0L
                    }
                    abandonVoiceAudioFocusIfIdle()
                    speech(SPEECH_ERROR, null, NO_RECOGNIZER.toFloat(), id)
                    return
                }
            recognizerOnDevice = canOnDevice
            recognizer = current
            current.setRecognitionListener(Listener())
        }
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
        intent.putExtra(
            RecognizerIntent.EXTRA_LANGUAGE_MODEL,
            RecognizerIntent.LANGUAGE_MODEL_FREE_FORM,
        )
        intent.putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
        intent.putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, packageName)
        intent.putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        if (listenHolding) {
            // Letting go of the microphone ends the turn, so a pause should not.
            intent.putExtra(
                RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS,
                HOLD_SILENCE_MS,
            )
            intent.putExtra(
                RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS,
                HOLD_SILENCE_MS,
            )
        } else if (speechPause > 0L) {
            intent.putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, speechPause)
            intent.putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, speechPause)
        }
        if (canOnDevice) {
            intent.putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        }
        recognizerListenId = id
        listeningActive = true
        try {
            current.startListening(intent)
        } catch (failed: RuntimeException) {
            listeningActive = false
            recognizerListenId = 0L
            if (canOnDevice && canDefault) {
                preferOnDevice = false
                recognizer?.destroy()
                recognizer = null
                listen(id)
                return
            }
            if (activeListenId == id) {
                activeListenId = 0L
            }
            abandonVoiceAudioFocusIfIdle()
            speech(SPEECH_ERROR, null, SpeechRecognizer.ERROR_CLIENT.toFloat(), id)
        }
    }

    fun speak(words: String?) {
        runOnUiThread {
            val text = (words ?: "").trim()
            cancelSpeechStartWatchdog()
            pendingChunks.clear()
            activeSession += 1
            pieceWords.clear()
            sessionPieces = 0
            activeUtterance = null
            streamSpeaking = false
            if (text.isEmpty()) {
                streamClosed = false
                abandonVoiceAudioFocusIfIdle()
                speech(SPEECH_SPOKEN, null, 1f)
                return@runOnUiThread
            }
            if (!activityResumed || isFinishing || isDestroyed || !requestVoiceAudioFocus()) {
                streamClosed = false
                abandonVoiceAudioFocusIfIdle()
                speech(SPEECH_INTERRUPTED, null, 0f)
                return@runOnUiThread
            }
            streamClosed = true
            pendingChunks.addLast(text)
            ensureVoiceAndDrain()
        }
    }

    fun speakChunk(words: String?) {
        runOnUiThread {
            val text = (words ?: "").trim()
            if (text.isEmpty()) {
                return@runOnUiThread
            }
            if (!activityResumed || isFinishing || isDestroyed || !requestVoiceAudioFocus()) {
                cancelSpeechStartWatchdog()
                pendingChunks.clear()
                streamClosed = false
                streamSpeaking = false
                activeUtterance = null
                activeSession += 1
                pieceWords.clear()
                voice?.stop()
                Loom.voiceLevel(0f)
                abandonVoiceAudioFocusIfIdle()
                speech(SPEECH_INTERRUPTED, null, 0f)
                return@runOnUiThread
            }
            if (!streamSpeaking) {
                cancelSpeechStartWatchdog()
                pendingChunks.clear()
                activeSession += 1
                pieceWords.clear()
                sessionPieces = 0
                activeUtterance = null
                streamClosed = false
                streamSpeaking = true
            }
            pendingChunks.addLast(text)
            ensureVoiceAndDrain()
        }
    }

    fun speakDone() {
        runOnUiThread {
            if (!streamSpeaking) {
                abandonVoiceAudioFocusIfIdle()
                return@runOnUiThread
            }
            streamClosed = true
            val engine = voice
            if (engine == null && pendingChunks.isEmpty()) {
                cancelSpeechStartWatchdog()
                streamClosed = false
                streamSpeaking = false
                abandonVoiceAudioFocusIfIdle()
                speech(SPEECH_SPOKEN, null, 1f)
                return@runOnUiThread
            }
            if (engine != null && voiceReady) {
                if (drainSpeech(engine) && streamClosed && activeUtterance == null && pendingChunks.isEmpty()) {
                    cancelSpeechStartWatchdog()
                    streamClosed = false
                    streamSpeaking = false
                    abandonVoiceAudioFocusIfIdle()
                    speech(SPEECH_SPOKEN, null, 1f)
                }
            }
        }
    }

    fun speakStop() {
        runOnUiThread {
            cancelSpeechStartWatchdog()
            pendingChunks.clear()
            streamClosed = false
            streamSpeaking = false
            activeUtterance = null
            activeSession += 1
            pieceWords.clear()
            Loom.voiceLevel(0f)
            voice?.stop()
            abandonVoiceAudioFocusIfIdle()
        }
    }

    private fun cancelSpeechStartWatchdog() {
        speechStartWatchdog?.let { mainHandler.removeCallbacks(it) }
        speechStartWatchdog = null
    }

    private fun scheduleSpeechStartWatchdog(session: Int) {
        cancelSpeechStartWatchdog()
        val watchdog =
            Runnable {
                speechStartWatchdog = null
                failSpeech(session)
            }
        speechStartWatchdog = watchdog
        mainHandler.postDelayed(watchdog, SPEECH_START_TIMEOUT_MS)
    }

    private fun failSpeech(session: Int) {
        if (session != activeSession) {
            return
        }
        cancelSpeechStartWatchdog()
        pendingChunks.clear()
        activeUtterance = null
        streamClosed = false
        streamSpeaking = false
        activeSession += 1
        pieceWords.clear()
        if (!voiceReady) {
            voice?.shutdown()
            voice = null
            voiceLanguage = null
        } else {
            voice?.stop()
        }
        Loom.voiceLevel(0f)
        abandonVoiceAudioFocusIfIdle()
        speech(SPEECH_SPOKEN, null, 0f)
    }

    /** Pre-warms TextToSpeech when a live call starts so the first spoken reply has no init lag. */
    fun warmVoice() {
        runOnUiThread {
            if (isFinishing || isDestroyed || voice != null) {
                return@runOnUiThread
            }
            voice = TextToSpeech(this) { status -> runOnUiThread { voiceStarted(status) } }
        }
    }

    private fun ensureVoiceAndDrain() {
        val engine = voice
        if (engine == null) {
            scheduleSpeechStartWatchdog(activeSession)
            voice = TextToSpeech(this) { status -> runOnUiThread { voiceStarted(status) } }
        } else if (voiceReady) {
            drainSpeech(engine)
        } else if (speechStartWatchdog == null) {
            scheduleSpeechStartWatchdog(activeSession)
        }
    }

    private fun voiceStarted(status: Int) {
        val engine = voice ?: return
        if (status != TextToSpeech.SUCCESS || !pickVoice(engine)) {
            cancelSpeechStartWatchdog()
            engine.shutdown()
            voice = null
            voiceReady = false
            voiceLanguage = null
            val hadWork = pendingChunks.isNotEmpty() || streamSpeaking || streamClosed
            pendingChunks.clear()
            streamClosed = false
            streamSpeaking = false
            activeUtterance = null
            activeSession += 1
            pieceWords.clear()
            Loom.voiceLevel(0f)
            abandonVoiceAudioFocusIfIdle()
            if (hadWork) {
                speech(SPEECH_SPOKEN, null, 0f)
            }
            return
        }
        engine.setAudioAttributes(voiceAudioAttributes())
        voiceReady = true
        engine.setOnUtteranceProgressListener(Reader())
        if (drainSpeech(engine) && streamClosed && activeUtterance == null && pendingChunks.isEmpty()) {
            cancelSpeechStartWatchdog()
            streamClosed = false
            streamSpeaking = false
            abandonVoiceAudioFocusIfIdle()
            speech(SPEECH_SPOKEN, null, 1f)
        }
    }

    private fun pickVoice(engine: TextToSpeech): Boolean {
        if (pickVoiceForLocale(engine, Locale.getDefault())) {
            return true
        }
        if (pickVoiceForLocale(engine, Locale.US)) {
            return true
        }
        val fallback = engine.defaultVoice ?: return false
        voiceLanguage = fallback.locale?.language
        return true
    }

    private fun pickVoiceForLocale(engine: TextToSpeech, target: Locale): Boolean {
        val targetLang = target.language
        if (targetLang.isNullOrEmpty()) {
            return false
        }
        val voices =
            try {
                engine.voices ?: emptySet()
            } catch (_: RuntimeException) {
                emptySet()
            }
        val installed =
            voices
                .filter {
                    !it.features.contains(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED) &&
                        it.locale.language.equals(targetLang, ignoreCase = true)
                }
                .sortedWith(
                    compareByDescending<Voice> { !it.isNetworkConnectionRequired }
                        .thenByDescending {
                            target.country.isNotEmpty() &&
                                it.locale.country.equals(target.country, ignoreCase = true)
                        }
                        .thenByDescending { it.quality }
                )
                .firstOrNull()
        if (installed != null) {
            engine.voice = installed
            voiceLanguage = targetLang.lowercase(Locale.ROOT)
            return true
        }
        val localeResult = engine.setLanguage(target)
        if (
            localeResult != TextToSpeech.LANG_MISSING_DATA &&
                localeResult != TextToSpeech.LANG_NOT_SUPPORTED
        ) {
            voiceLanguage = targetLang.lowercase(Locale.ROOT)
            return true
        }
        return false
    }

    /** Lightweight script and stopword detector so Android TTS switches voice to match replies. */
    private fun detectSpeechLocale(text: String): Locale? {
        var kana = 0
        var hangul = 0
        var cjk = 0
        var devanagari = 0
        var cyrillic = 0
        var arabic = 0
        var latin = 0
        var esMarks = 0
        var frMarks = 0
        var ptMarks = 0
        var deMarks = 0

        for (ch in text) {
            val code = ch.code
            when {
                code in 0x3040..0x30FF || code in 0x31F0..0x31FF -> kana += 1
                code in 0xAC00..0xD7AF -> hangul += 1
                code in 0x4E00..0x9FFF || code in 0x3400..0x4DBF -> cjk += 1
                code in 0x0900..0x097F -> devanagari += 1
                code in 0x0400..0x04FF -> cyrillic += 1
                code in 0x0600..0x06FF -> arabic += 1
                ch == '¿' || ch == '¡' || ch == 'ñ' || ch == 'Ñ' -> {
                    esMarks += 1
                    latin += 1
                }
                ch == 'ã' || ch == 'Ã' || ch == 'õ' || ch == 'Õ' -> {
                    ptMarks += 1
                    latin += 1
                }
                ch == 'ß' || ch == 'ä' || ch == 'Ä' || ch == 'ö' || ch == 'Ö' || ch == 'ü' || ch == 'Ü' -> {
                    deMarks += 1
                    latin += 1
                }
                ch == 'œ' || ch == 'Œ' || ch == 'ê' || ch == 'Ê' || ch == 'è' || ch == 'È' ||
                    ch == 'ù' || ch == 'Ù' || ch == 'â' || ch == 'Â' || ch == 'î' || ch == 'Î' ||
                    ch == 'ô' || ch == 'Ô' -> {
                    frMarks += 1
                    latin += 1
                }
                ch.isLetter() -> latin += 1
            }
        }

        if (kana >= 2) return Locale.JAPANESE
        if (hangul >= 2) return Locale.KOREAN
        if (devanagari >= 3 && devanagari * 2 >= latin) return Locale.forLanguageTag("hi")
        if (cyrillic >= 3 && cyrillic * 2 >= latin) return Locale.forLanguageTag("ru")
        if (arabic >= 3 && arabic * 2 >= latin) return Locale.forLanguageTag("ar")
        if (cjk >= 2 && cjk * 2 >= latin) return Locale.SIMPLIFIED_CHINESE
        if (latin < 6) return null

        var en = 0
        var es = esMarks * 2
        var fr = frMarks
        var pt = ptMarks * 2
        var it = 0
        var de = deMarks * 2

        val words = text.split(Regex("[^\\p{L}']+"))
        for (raw in words) {
            if (raw.length < 2) continue
            val word = raw.lowercase(Locale.ROOT)
            if (
                word.startsWith("c'") ||
                    word.startsWith("qu'") ||
                    word.startsWith("l'") ||
                    word.startsWith("d'") ||
                    word.startsWith("j'")
            ) {
                fr += 2
            }
            when (word) {
                "the", "and", "that", "this", "with", "from", "have", "your", "are", "was",
                "for", "not", "you", "can", "will", "here", "there", "what", "when", "which" ->
                    en += 1
                "los", "las", "una", "pero", "más", "están", "este", "esta", "también",
                "puede", "porque", "hola", "gracias", "muy", "sin", "con", "del" -> es += 1
                "les", "des", "dans", "pour", "pas", "avec", "vous", "nous", "très", "est",
                "sont", "cette", "bonjour", "merci", "aussi", "tout", "être" -> fr += 1
                "não", "você", "vocês", "uma", "também", "isso", "olá", "obrigado", "obrigada",
                "pelo", "pela", "muito", "aqui", "agora", "então", "com" -> pt += 1
                "che", "non", "sono", "della", "delle", "degli", "questo", "questa", "anche",
                "perché", "più", "ciao", "grazie", "tutto", "molto", "dove", "quando" -> it += 1
                "und", "der", "die", "das", "nicht", "ist", "mit", "für", "auf", "eine",
                "ein", "auch", "aber", "hallo", "danke", "oder", "sind", "wird" -> de += 1
                "mais" -> {
                    fr += 1
                    pt += 1
                }
                "que", "por", "para", "como", "está", "sobre" -> {
                    es += 1
                    pt += 1
                }
            }
        }

        val candidates =
            listOf(
                Locale.forLanguageTag("es") to es,
                Locale.FRENCH to fr,
                Locale.forLanguageTag("pt") to pt,
                Locale.ITALIAN to it,
                Locale.GERMAN to de,
            )
        val best = candidates.maxByOrNull { it.second } ?: return null
        if (best.second >= 2 && best.second > en) {
            return best.first
        }
        if (en >= 2 && en > best.second) {
            return Locale.ENGLISH
        }
        return null
    }

    private fun drainSpeech(engine: TextToSpeech): Boolean {
        val session = activeSession
        val wasIdle = activeUtterance == null
        var queuedAny = false
        while (pendingChunks.isNotEmpty()) {
            val chunk = pendingChunks.removeFirst()
            val detected = detectSpeechLocale(chunk)
            if (detected != null && !detected.language.equals(voiceLanguage, ignoreCase = true)) {
                pickVoiceForLocale(engine, detected)
            }
            val items = pieces(chunk, TextToSpeech.getMaxSpeechInputLength())
            for (piece in items) {
                val id = "words-$session-$sessionPieces"
                val mode = if (sessionPieces == 0) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
                sessionPieces += 1
                pieceWords[id] = piece
                activeUtterance = id
                val queued =
                    try {
                        engine.setSpeechRate(speechRate)
                        val params = Bundle().apply {
                            putFloat(TextToSpeech.Engine.KEY_PARAM_VOLUME, speechVolume)
                        }
                        engine.speak(piece, mode, params, id)
                    } catch (failed: RuntimeException) {
                        Log.w("Patchwork", "text-to-speech failed to queue piece", failed)
                        TextToSpeech.ERROR
                    }
                if (queued != TextToSpeech.SUCCESS) {
                    failSpeech(session)
                    return false
                }
                queuedAny = true
            }
        }
        if (queuedAny && wasIdle) {
            scheduleSpeechStartWatchdog(session)
        }
        return true
    }

    private inner class Reader : UtteranceProgressListener() {
        override fun onStart(id: String?) {
            runOnUiThread {
                if (id == null || !id.startsWith("words-$activeSession-")) {
                    return@runOnUiThread
                }
                cancelSpeechStartWatchdog()
                Loom.voicePulse(0.75f)
            }
        }

        override fun onRangeStart(utteranceId: String?, start: Int, end: Int, frame: Int) {
            val utterance = utteranceId ?: return
            val piece = pieceWords[utterance] ?: return
            val from = start.coerceIn(0, piece.length)
            val word = piece.substring(from, end.coerceIn(from, piece.length))
            runOnUiThread {
                if (utterance.startsWith("words-$activeSession-")) {
                    cancelSpeechStartWatchdog()
                    Loom.voicePulse(0.9f)
                    speech(SPEECH_WORD, word, 0f)
                }
            }
        }

        override fun onDone(id: String?) {
            runOnUiThread {
                val piece = id?.let { pieceWords.remove(it) }
                if (id == null || !id.startsWith("words-$activeSession-")) {
                    return@runOnUiThread
                }
                cancelSpeechStartWatchdog()
                // Engines that report no words still light each piece once it is read.
                val last = piece?.trim()?.split(Regex("\\s+"))?.lastOrNull()
                if (last != null) {
                    speech(SPEECH_WORD, last, 0f)
                }
                if (id == activeUtterance && pendingChunks.isEmpty()) {
                    activeUtterance = null
                    Loom.voiceLevel(0f)
                    if (streamClosed) {
                        streamClosed = false
                        streamSpeaking = false
                        abandonVoiceAudioFocusIfIdle()
                        speech(SPEECH_SPOKEN, null, 1f)
                    }
                } else if (activeUtterance != null) {
                    scheduleSpeechStartWatchdog(activeSession)
                }
            }
        }

        @Deprecated("Deprecated in Java")
        override fun onError(id: String?) {
            failed(id)
        }

        override fun onError(id: String?, code: Int) {
            failed(id)
        }

        private fun failed(id: String?) {
            runOnUiThread {
                val session = activeSession
                if (id != null && id.startsWith("words-$session-")) {
                    failSpeech(session)
                }
            }
        }
    }

    @Suppress("DEPRECATION") // TRIM_MEMORY_RUNNING_LOW is still delivered on API 30-33.
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            Loom.trimMemory()
            Loom.send(0, Loom.LOW_MEMORY, null, 0f, 0f)
        }
    }

    override fun onLowMemory() {
        super.onLowMemory()
        Loom.trimMemory()
        Loom.send(0, Loom.LOW_MEMORY, null, 0f, 0f)
    }

    override fun onDestroy() {
        hostDisplay.stop()
        power.removeThermalStatusListener(thermalListener)
        pendingListen?.let { mainHandler.removeCallbacks(it) }
        pendingListen = null
        cancelSpeechStartWatchdog()
        waitingScanner = null
        setKeepScreenOn(false)
        dismissPopup()
        activeToast?.cancel()
        activeToast = null
        setBackEnabled(false)
        recognizer?.let {
            it.destroy()
            recognizer = null
        }
        voice?.shutdown()
        voice = null
        voiceReady = false
        voiceLanguage = null
        pieceWords.clear()
        unregisterNetworkMonitor()
        unregisterAudioMonitors()
        abandonVoiceAudioFocus()
        clearCommunicationDevice()
        Loom.detach(this)
        super.onDestroy()
    }

    private inner class Listener : RecognitionListener {
        override fun onReadyForSpeech(params: Bundle?) {
            val id = recognizerListenId
            if (id == 0L || id != activeListenId) {
                return
            }
            busyRetries = 0
            lastRms = Float.NaN
            rmsSince = SystemClock.uptimeMillis()
            micSilent = false
            speech(SPEECH_READY, null, 0f, id)
        }

        override fun onBeginningOfSpeech() {}

        override fun onRmsChanged(rmsdB: Float) {
            val id = recognizerListenId
            if (id == 0L || id != activeListenId) {
                return
            }
            val level = ((rmsdB + 2f) / 12f).coerceIn(0f, 1f)
            Loom.voiceLevel(level)
            // A microphone that sends nothing reports the very same level every time.
            val now = SystemClock.uptimeMillis()
            if (rmsdB != lastRms) {
                lastRms = rmsdB
                rmsSince = now
                if (micSilent) {
                    micSilent = false
                    speech(SPEECH_SILENT, null, 0f, id)
                }
            } else if (!micSilent && listeningActive && now - rmsSince > SILENT_MS) {
                micSilent = true
                speech(SPEECH_SILENT, null, 1f, id)
            }
        }

        override fun onBufferReceived(buffer: ByteArray?) {}

        override fun onEndOfSpeech() {
            Loom.voiceLevel(0f)
        }

        override fun onError(error: Int) {
            Loom.voiceLevel(0f)
            val id = recognizerListenId
            if (id == 0L || !listeningActive) {
                return
            }
            val onDeviceFailed =
                recognizerOnDevice &&
                    (error == SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE ||
                        error == SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED ||
                        error == SpeechRecognizer.ERROR_SERVER_DISCONNECTED ||
                        error == SpeechRecognizer.ERROR_CLIENT ||
                        error == SpeechRecognizer.ERROR_SERVER ||
                        error == SpeechRecognizer.ERROR_NETWORK)
            if (!offlineRecognition && onDeviceFailed && SpeechRecognizer.isRecognitionAvailable(this@PatchworkActivity)) {
                if (id != activeListenId) {
                    return
                }
                preferOnDevice = false
                recognizer?.destroy()
                recognizer = null
                listen(id)
                return
            }
            if (error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY && busyRetries < 3) {
                if (id != activeListenId) {
                    return
                }
                busyRetries += 1
                recognizer?.cancel()
                val retry = Runnable {
                    pendingListen = null
                    if (listeningActive && activeListenId == id) {
                        listen(id)
                    }
                }
                pendingListen = retry
                mainHandler.postDelayed(retry, 220L)
                return
            }
            listeningActive = false
            if (activeListenId == id) {
                activeListenId = 0L
            }
            recognizerListenId = 0L
            abandonVoiceAudioFocusIfIdle()
            speech(SPEECH_ERROR, null, error.toFloat(), id)
        }

        override fun onResults(results: Bundle?) {
            val id = recognizerListenId
            listeningActive = false
            Loom.voiceLevel(0f)
            if (id == 0L) {
                abandonVoiceAudioFocusIfIdle()
                return
            }
            if (activeListenId == id) {
                activeListenId = 0L
            }
            recognizerListenId = 0L
            abandonVoiceAudioFocusIfIdle()
            speech(SPEECH_FINAL, best(results), 0f, id)
        }

        override fun onPartialResults(results: Bundle?) {
            val id = recognizerListenId
            if (id == 0L || id != activeListenId) {
                return
            }
            speech(SPEECH_PARTIAL, best(results), 0f, id)
        }

        override fun onEvent(type: Int, params: Bundle?) {}
    }

    companion object {
        private const val ASK_CAMERA = 3

        /** The request code of the file picker. */
        private const val PICK_TOKEN = "pendingPickToken"
        private const val PICK_FILES = 1
        /** The request code of the microphone permission. */
        private const val ASK_MICROPHONE = 2
        /** The largest file the picker reads, as the Patchwork takes about 80 MB a message. */
        private const val MOST_BYTES = 50 * 1024 * 1024
        /** Upper bound on a downloaded Android update APK before abandoning the session. */
        private const val MAX_APK_BYTES = 200L * 1024L * 1024L

        // What nativeSpeech's `kind` says.
        private const val SPEECH_READY = 0
        private const val SPEECH_PARTIAL = 1
        private const val SPEECH_FINAL = 2
        private const val SPEECH_ERROR = 3
        private const val SPEECH_SPOKEN = 5
        private const val SPEECH_WORD = 6
        private const val SPEECH_HOLD = 7
        private const val SPEECH_SPEAK = 8
        private const val SPEECH_SILENT = 9
        private const val SPEECH_INTERRUPTED = 10
        /** How long the microphone's level must stay unchanged to count as silent. */
        private const val SILENT_MS = 3_000L
        private const val HOLD_SILENCE_MS = 10_000L
        /** How long to defer ASR start after the call start chime so the mic does not capture it. */
        private const val START_CHIME_GUARD_MS = 380L
        /** Splash stays up until the first guest frame, and no longer than this. */
        private const val SPLASH_HOLD_MS = 2_000L
        /** How long to wait for TextToSpeech to start a queued utterance before recovering. */
        private const val SPEECH_START_TIMEOUT_MS = 8_000L
        private const val HOLD_PAD_DP = 16f

        // The connected devices a call can listen with instead of the phone's own microphone.
        private val HEADSET_TYPES =
            setOf(
                AudioDeviceInfo.TYPE_WIRED_HEADSET,
                AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
                AudioDeviceInfo.TYPE_BLE_HEADSET,
                AudioDeviceInfo.TYPE_USB_HEADSET,
            )
        /** The error sent when the phone has no speech recognizer. */
        private const val NO_RECOGNIZER = -1
        /** The error sent when the person refuses the microphone. */
        private const val REFUSED = -2

        /** The action of the intent the installer answers with, through onNewIntent. */
        private const val INSTALLED = "dev.patchwork.ade.android.INSTALLED"
        /** PendingIntent.FLAG_MUTABLE, from API 31: the installer adds its status to the intent. */
        private const val MUTABLE = 0x02000000

        // What nativeInstall's `kind` says.
        private const val INSTALL_DOWNLOADING = 0
        private const val INSTALL_INSTALLING = 1
        private const val INSTALL_CANCELLED = 2
        private const val INSTALL_FAILED = 3

        private fun decodeSha256Hex(hex: String): ByteArray? {
            if (hex.length != 64) return null
            val out = ByteArray(32)
            for (i in 0 until 32) {
                val hi = Character.digit(hex[i * 2], 16)
                val lo = Character.digit(hex[i * 2 + 1], 16)
                if (hi < 0 || lo < 0) return null
                out[i] = ((hi shl 4) or lo).toByte()
            }
            return out
        }

        private fun dark(config: Configuration): Boolean =
            (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

        private fun parse(arg: String?): Int =
            try {
                arg?.toInt() ?: 0
            } catch (bad: NumberFormatException) {
                0
            }

        private fun parseLong(arg: String?): Long = arg?.toLongOrNull() ?: 0L

        private fun parseSpeechStart(arg: String?): Pair<Long, Boolean> {
            if (arg.isNullOrEmpty()) return 0L to false
            if (arg == "hold") return 0L to true
            val colon = arg.indexOf(':')
            return if (colon >= 0) {
                val id = arg.substring(0, colon).toLongOrNull() ?: 0L
                val holding = arg.substring(colon + 1) == "hold"
                id to holding
            } else {
                (arg.toLongOrNull() ?: 0L) to false
            }
        }

        /** The predefined vibration for the app's haptic `kind`. */
        private fun hapticEffect(kind: Int): Int =
            when (kind) {
                1, 4, 6, 10, 17, 19, 21, 22, 23, 25, 29 -> VibrationEffect.EFFECT_CLICK
                2, 9, 32 -> VibrationEffect.EFFECT_HEAVY_CLICK
                7, 8, 20, 30 -> VibrationEffect.EFFECT_DOUBLE_CLICK
                else -> VibrationEffect.EFFECT_TICK
            }

        /** The name the picker shows for `uri`, or "file". */
        private fun nameOf(resolver: ContentResolver, uri: Uri): String {
            try {
                resolver
                    .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    .use { cursor ->
                        if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
                            return cursor.getString(0)
                        }
                    }
            } catch (unreadable: RuntimeException) {
                // Falls back to a plain name below.
            }
            return "file"
        }

        /** What `uri` holds, or null when it cannot be read or is over MOST_BYTES. */
        private fun read(resolver: ContentResolver, uri: Uri): ByteArray? {
            try {
                resolver.openInputStream(uri).use { input ->
                    if (input == null) {
                        return null
                    }
                    val out = ByteArrayOutputStream()
                    val chunk = ByteArray(64 * 1024)
                    var n: Int
                    while (input.read(chunk).also { n = it } != -1) {
                        if (out.size() + n > MOST_BYTES) {
                            return null
                        }
                        out.write(chunk, 0, n)
                    }
                    return out.toByteArray()
                }
            } catch (unreadable: Exception) {
                return null
            }
        }

        /** Sends nativeInstall, unless Rust has not registered it yet. */
        private fun reportInstall(kind: Int, text: String?, value: Float) {
            try {
                nativeInstall(kind, text, value)
            } catch (notYet: UnsatisfiedLinkError) {
                // Nothing is listening for it yet.
            }
        }

        private fun speech(kind: Int, text: String?, value: Float, session: Long = 0L) {
            try {
                nativeSpeech(session, kind, text, value)
            } catch (notYet: UnsatisfiedLinkError) {
                // Rust registers the natives as it starts; nothing listens before then.
            }
        }

        private fun pieces(text: String, most: Int): List<String> {
            val out = ArrayList<String>()
            var rest = text
            while (rest.isNotEmpty()) {
                if (rest.length <= most) {
                    out.add(rest)
                    break
                }
                var cut = rest.lastIndexOf(' ', most)
                if (cut <= 0) {
                    cut = most
                }
                out.add(rest.substring(0, cut))
                rest = rest.substring(cut).trim()
            }
            return out
        }

        /** The first of the phrases in `results`, or "". */
        private fun best(results: Bundle?): String {
            val heard = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
            return if (heard == null || heard.isEmpty()) "" else heard[0]
        }

        /** Speech moved on: 0 ready, 1 partial words, 2 the final phrase, 3 an error, 4 a level, 5 read aloud. */
        @JvmStatic external fun nativeSpeech(session: Long, kind: Int, text: String?, value: Float)

        /** A picked file, its bytes null when it could not be read whole. */
        @JvmStatic external fun nativeFile(token: Long, name: String?, data: ByteArray?)

        /** An update moved on: 0 downloading, 1 installing, 2 cancelled, 3 failed. */
        @JvmStatic external fun nativeInstall(kind: Int, text: String?, value: Float)
    }
}
