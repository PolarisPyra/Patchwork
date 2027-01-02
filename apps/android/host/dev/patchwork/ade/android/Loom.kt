package dev.patchwork.ade.android

import android.animation.LayoutTransition
import android.animation.ValueAnimator
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Outline
import android.graphics.PorterDuff
import android.graphics.RenderEffect
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.Spannable
import android.text.SpannableString
import android.text.Spanned
import android.text.TextPaint
import android.text.TextUtils
import android.text.TextWatcher
import android.text.method.ArrowKeyMovementMethod
import android.text.method.LinkMovementMethod
import android.text.style.BackgroundColorSpan
import android.text.style.ClickableSpan
import android.text.style.ForegroundColorSpan
import android.text.style.LeadingMarginSpan
import android.text.style.QuoteSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.ViewTreeObserver
import android.view.accessibility.AccessibilityNodeInfo
import android.view.animation.PathInterpolator
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.view.KeyEvent
import android.view.WindowInsets
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.ScrollView
import android.widget.TextView

/**
 * Builds the app's screen out of Android views. The Rust guest describes the screen as a tree of
 * Loom elements and sends each change as a frame of operations; this inserts, moves, updates and
 * removes the views those operations name, and sends what the person does back as events.
 */
object Loom {
    const val ACTIVATE = 0
    const val TEXT = 1
    const val FOCUS = 2
    const val BLUR = 3
    const val SUBMIT = 4
    const val LONG = 5
    const val SCROLL = 6
    const val BACK = 7
    const val RESUME = 8
    const val PAUSE = 9
    const val APPEARANCE = 10
    const val DRAWER = 11
    const val DISMISS = 12
    const val SWIPE = 13
    const val POPUP = 14
    const val PRESS = 15
    const val RELEASE = 16
    const val LOW_MEMORY = 17
    const val NETWORK_CHANGED = 18
    const val BACKGROUND = 19
    const val REDUCED_MOTION = 21
    const val POINTER_MOVE = 22
    const val KEYBOARD = 23
    const val DISCONNECTED = 24
    const val THERMAL = 25

    /** Kinds of float sample the host sends the guest through `nativeSample`. */
    const val PAN_SAMPLE = 1
    const val PINCH_SAMPLE = 2
    const val LAYOUT_SAMPLE = 3
    const val SIZE_SAMPLE = 4
    const val DISPLAY_SAMPLE = 5

    /** The contract text the guest reads to learn what this host implements. */
    const val CAPABILITIES =
        "contract=1;built=2;required=UIManager,Keyboard,Timing,Storage;" +
            "optional=KeyboardSettled,ScheduledKeyframes,PortalSlots,PanPinch,MotionDeclare"
    @Volatile
    private var systemReducedMotion = false
    @Volatile
    private var preferenceReducedMotion = false
    val motionReduced: Boolean
        get() = systemReducedMotion || preferenceReducedMotion

    @JvmStatic
    fun setPreferenceReducedMotion(reduced: Boolean) {
        preferenceReducedMotion = reduced
        restSelfDrawn()
    }

    @JvmStatic
    fun setSystemReducedMotion(reduced: Boolean) {
        systemReducedMotion = reduced
        restSelfDrawn()
    }

    /** Lets the views that draw their own motion settle to the new setting. */
    private fun restSelfDrawn() {
        UI.post {
            for (view in VIEWS.values) {
                if (view is DownloadSpinnerView) {
                    view.invalidate()
                }
            }
        }
    }

    private const val ARRIVE_MS = 150L
    private const val MOST_ARRIVED = 3
    private const val APPEAR_FROM = 0.6f
    private val ENTER = PathInterpolator(0.2f, 0f, 0f, 1f)

    private const val L_ACTIVATE = 1
    private const val L_TEXT = 2
    private const val L_FOCUS = 4
    private const val L_KEY = 8
    private const val L_SCROLL = 16
    private const val L_POINTER = 32
    private const val L_POINTER_MOVE = 64
    private const val L_PAN = 128
    private const val L_PINCH = 256

    private const val CHIP = 32
    private const val SCALE = 64
    private const val MUTED = 128
    private const val QUOTE = 256
    private const val MARGIN = 512

    private const val K_TEXT = 3
    private const val K_IMAGE = 4
    private const val K_INPUT = 5
    private const val K_CANVAS = 6
    private const val K_SCROLL = 7
    private const val K_OVERLAY = 10
    private const val K_MEDIA = 11
    private const val K_PORTAL = 12

    private const val NEAR_TOP_DP = 240
    private const val AT_BOTTOM_DP = 48
    private const val MAX_IMAGE_SIDE = 3200
    private const val MAX_IMAGE_PIXELS = 8_000_000L
    private const val MAX_THUMB_SIDE = 256
    private const val MAX_THUMB_PIXELS = 256L * 256L

    private const val TAG = "Patchwork"
    private val WHITESPACE = Regex("\\s+")
    private val UI = Handler(Looper.getMainLooper())
    private val VIEWS = HashMap<Long, View>()
    private val IMAGE_VIEWS = HashMap<String, MutableSet<View>>()
    private val IMAGES = HashMap<String, Bitmap>()
    private val ICONS = HashMap<String, Bitmap>()

    @Volatile private var activity: PatchworkActivity? = null
    /** True once a guest frame has been applied. The splash stays up until then. */
    @Volatile private var drewFrame = false
    private var root: Flex? = null
    /**
     * The view the guest marks with `morph`, whose layout changes are played along the keyboard
     * animation, and the change in progress.
     */
    private var morphRoot: View? = null
    private var morph: Morph? = null
    /**
     * The keyboard fraction at which the current morph was born. A shape change that arrives
     * after the keyboard has already moved starts from what is on screen and catches up, instead
     * of jumping to that fraction.
     */
    private var morphBorn = 0f
    /** True while [follow] is reading the layout, so that pass is not reported as the settled size. */
    private var capturingMorph = false
    /** How far the running keyboard animation is; below zero when there is none. */
    private var imeFraction = -1f
    private var frame: Drawer? = null
    private var portalLayer: FrameLayout? = null
    private val PORTAL_SLOTS = HashMap<Int, View>()
    private var activeDots: VoiceDotsView? = null
    /** The app's root view, which moves screens and the menu with the finger. */
    val drawer: Drawer?
        get() = frame
    private var density = 1f

    init {
        System.loadLibrary("patchwork_android")
    }

    @JvmStatic external fun nativeStart(activity: PatchworkActivity, filesDir: String, dark: Boolean)

    @JvmStatic external fun nativeEvent(id: Long, kind: Int, text: String?, x: Float, y: Float)

    @JvmStatic external fun nativeSvg(path: String, px: Int): IntArray?

    @JvmStatic external fun nativeCamera(luma: ByteArray?, width: Int, height: Int)

    @JvmStatic external fun nativeSample(id: Long, kind: Int, text: String?, values: FloatArray)

    @JvmStatic external fun nativeCapabilities(text: String)

    /** The splash waits until the first guest frame. A new activity starts that wait over. */
    @JvmStatic
    fun holdFirstFrame() {
        drewFrame = false
    }

    /** True once [apply] has put a guest frame on screen. */
    @JvmStatic
    fun hasDrawn(): Boolean = drewFrame

    /** Makes the view the screen is built in, for a new activity. */
    @JvmStatic
    fun attach(owner: PatchworkActivity): View {
        drewFrame = false
        activity?.let(::detach)
        activity = owner
        val newDensity = owner.resources.displayMetrics.density
        if (density != newDensity) {
            ICONS.clear()
        }
        density = newDensity
        VIEWS.clear()
        IMAGE_VIEWS.clear()
        activeDots = null
        val root = Flex(owner)
        this.root = root
        root.axis = Flex.DEPTH
        root.justify = Flex.STRETCH
        val frame = Drawer(owner)
        this.frame = frame
        frame.addView(
            root,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
            )
        )
        val portals = FrameLayout(owner)
        portals.layoutParams =
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT
            )
        frame.addView(portals)
        this.portalLayer = portals
        PORTAL_SLOTS.clear()
        return frame
    }

    /** Drops the activity and its views when `owner` is destroyed so it can be collected. */
    @JvmStatic
    fun detach(owner: PatchworkActivity) {
        if (activity !== owner) {
            return
        }
        morph = null
        morphRoot = null
        morphBorn = 0f
        imeFraction = -1f
        send(0, DISCONNECTED, null, 0f, 0f)
        root?.let(::forget)
        portalLayer?.let(::forget)
        activity = null
        root = null
        frame = null
        portalLayer = null
        PORTAL_SLOTS.clear()
        activeDots = null
        VIEWS.clear()
        IMAGE_VIEWS.clear()
    }

    /** Drops cached icon and image bitmaps under memory pressure, keeping any fullscreen image. */
    @JvmStatic
    fun trimMemory() {
        ICONS.clear()
        val keep = HashSet<String>()
        for (view in VIEWS.values) {
            val n = node(view)
            val src = n?.src
            if (
                n != null &&
                n.kind == K_IMAGE &&
                n.fit != "cover" &&
                src != null &&
                src.startsWith("data:")
            ) {
                keep.add(src.substring(5))
            }
        }
        val it = IMAGES.entries.iterator()
        while (it.hasNext()) {
            val entry = it.next()
            if (!keep.contains(entry.key)) {
                it.remove()
            }
        }
    }

    @JvmStatic
    fun send(id: Long, kind: Int, text: String?, x: Float, y: Float) {
        nativeEvent(id, kind, text, x, y)
    }

    /** Sends the guest a float sample: a pan or pinch gesture, or a declared view's geometry. */
    @JvmStatic
    fun sendSample(id: Long, kind: Int, text: String?, values: FloatArray) {
        nativeSample(id, kind, text, values)
    }

    /** Tells the guest what this host implements, once the guest has started. */
    @JvmStatic
    fun declareCapabilities() {
        nativeCapabilities(CAPABILITIES)
    }

    /** Read on explicit guest paste. Never retain clipboard contents across focus changes. */
    @JvmStatic
    fun clipboardText(): String? {
        val owner = activity ?: return null
        val clipboard = owner.getSystemService(android.content.ClipboardManager::class.java)
        val clip = clipboard.primaryClip ?: return null
        if (clip.itemCount == 0) return null
        return clip.getItemAt(0).text?.toString()
    }

    @JvmStatic
    fun frame(data: ByteArray) {
        val owner = activity ?: return
        UI.post { if (activity === owner) apply(data) }
    }

    @JvmStatic
    fun image(key: String, data: ByteArray) {
        val isThumb = key.startsWith("chat-file-thumb-") || key.startsWith("chat-att-thumb-")
        val bitmap: Bitmap? = decodeBitmap(data, isThumb)
        UI.post {
            if (bitmap == null) {
                IMAGES.remove(key)
            } else {
                IMAGES[key] = bitmap
            }
            val src = "data:$key"
            val targets = IMAGE_VIEWS[src]?.toList()
            if (targets != null) {
                for (view in targets) {
                    val n = node(view)
                    if (n != null && src == n.src) {
                        n.dirtyImage = true
                        finish(view, n)
                    }
                }
            }
        }
    }

    private fun decodeBitmap(data: ByteArray, thumb: Boolean): Bitmap? {
        if (data.isEmpty()) {
            return null
        }
        val maxSide = if (thumb) MAX_THUMB_SIDE else MAX_IMAGE_SIDE
        val maxPixels = if (thumb) MAX_THUMB_PIXELS else MAX_IMAGE_PIXELS
        val bounds = BitmapFactory.Options()
        bounds.inJustDecodeBounds = true
        BitmapFactory.decodeByteArray(data, 0, data.size, bounds)
        val w = bounds.outWidth
        val h = bounds.outHeight
        if (w <= 0 || h <= 0) {
            return null
        }
        var sample = 1
        while (
            w / sample > maxSide ||
            h / sample > maxSide ||
            (w / sample).toLong() * (h / sample).toLong() > maxPixels
        ) {
            sample *= 2
        }
        val opts = BitmapFactory.Options()
        opts.inSampleSize = sample
        return BitmapFactory.decodeByteArray(data, 0, data.size, opts)
    }

    // GPUI guards can outlive the activity and may be dropped on any thread.
    var screenGuards = 0
        private set

    @JvmStatic
    fun call(method: String, arg: String?) {
        UI.post {
            when (method) {
                "screen_acquire" -> screenGuards++
                "screen_release" -> screenGuards--
                else -> {
                    activity?.call(method, arg)
                    return@post
                }
            }
            activity?.updateScreenGuard()
        }
    }

    @JvmStatic
    fun voiceLevel(level: Float) {
        UI.post {
            activeDots?.pushLevel(level)
        }
    }

    @JvmStatic
    fun voicePulse(strength: Float = 0.85f) {
        UI.post {
            activeDots?.pushLevel(strength)
        }
    }

    class N {
        var id = 0L
        var kind = 0
        var listen = 0
        val lp = Flex.LP()
        var inner: Flex? = null
        var pad = intArrayOf(-1, -1, -1, -1, -1, -1, -1)
        var background: Int? = null
        var borderColor: Int? = null
        var press: Int? = null
        var radius = 0f
        var flatBottom = false
        var borderWidth = 0f
        var clip = false
        var goal = false
        var appeared = false
        var focusJob: Runnable? = null
        var internal = 0
        var text: String? = ""
        var runs: String? = null
        var links: String? = null
        var linkColor: Int? = null
        var codeBackground: Int? = null
        var mutedColor: Int? = null
        var quoteColor: Int? = null
        var chipRadius = 0f
        var lastTextKey: String? = null
        var src: String? = null
        var tint: Int? = null
        var fit: String? = null
        var value: String? = null
        var valueSeq = Long.MIN_VALUE
        var focused = false
        var applying = false
        var stick = false
        var scrollEnd = Long.MIN_VALUE
        var atBottom = true
        var nearTop = false
        var nearBottom = false
        var unstuck = false
        var anchor: View? = null
        var anchorOffset = 0
        var scrollHost: ViewGroup? = null
        /** Held offset in px; -1 when released (Leyline `n1.b`). */
        var scrollHoldTarget = -1
        /** Last applied offset in px; -1 when released (Leyline `n1.c`). */
        var scrollHoldLast = -1
        /** True while a correction is applied (Leyline `n1.d`). */
        var scrollHoldBusy = false
        /** Saved overscroll mode while held (Leyline `n1.e`). */
        var scrollHoldOverScrollMode: Int? = null
        var scrollHoldObserver: android.view.ViewTreeObserver? = null
        var scrollHoldListener: android.view.ViewTreeObserver.OnPreDrawListener? = null
        var scrollHoldAttachListener: View.OnAttachStateChangeListener? = null
        var adjustingScrollHold = false
        var dirtyBox = false
        var dirtyText = false
        var dirtyPad = false
        var dirtyImage = false
        var dirtyListen = false
        var dirtyInput = false
        var dirtyLayout = false
        var inputKind = "text"
        var multiline = false
        var maxLines = 0
        var selectable = false
        var blurDp = 0f
        var blurAnimator: ValueAnimator? = null
        var hint: String? = null
        var hintItalic = false
        var portalSlot: Int? = null
        var keyframesText: String? = null
        var keyframeRunners: HashMap<Int, KeyframesRunner>? = null
        var motionName: String? = null
        var motionDeclare: String? = null
        var morph = false
        var layoutWatcher: View.OnLayoutChangeListener? = null
        var layoutSample: FloatArray? = null
        var sizeSample: FloatArray? = null
        internal var panPinch: PanPinch? = null
        var portalOutlineRadius = 0f
    }

    /** Shows the field's placeholder, in italics when it is words being heard. */
    private fun hint(view: TextView, n: N) {
        val words = n.hint
        view.hint = if (words != null && n.hintItalic) {
            SpannableString(words).apply {
                setSpan(StyleSpan(Typeface.ITALIC), 0, words.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        } else {
            words
        }
    }

    private fun node(view: View): N? {
        return view.tag as? N
    }

    private fun apply(data: ByteArray) {
        if (activity == null) {
            return
        }
        val ops: List<Frames.Op>
        try {
            ops = Frames.decode(data)
        } catch (broken: Frames.Malformed) {
            Log.e(TAG, "a frame was turned down: " + broken.message)
            noteDrawn()
            return
        }
        // A frame that never touches the composer must not measure it. Measuring mid-rise drops
        // a vsync and the keyboard jumps. The snapshot is taken only when this frame does.
        val reshaping = subject()?.takeIf { imeFraction >= 0f && frameTouches(ops, it) }
        val before = reshaping?.let { root ->
            // A change that lands while another is still moving starts from where that one was
            // heading, so no view is ever captured halfway between two layouts.
            morph?.end ?: Morph.capture(root)
        }
        try {
            for (op in ops) {
                when (op.tag) {
                    Frames.INSERT -> insert(op.parent, op.index, op.id, op.kind, op.props)
                    Frames.REMOVE -> remove(op.id)
                    Frames.MOVE -> move(op.parent, op.id, op.index)
                    else -> update(op.id, op.props, op.gone)
                }
            }
        } catch (broken: RuntimeException) {
            Log.e(TAG, "a frame did not apply", broken)
        }
        if (before != null) {
            subject()?.let { follow(it, before) }
        }
        noteDrawn()
    }

    /** Lets the splash leave once a frame has been applied. The next draw is what shows the top bar. */
    private fun noteDrawn() {
        if (drewFrame) {
            return
        }
        drewFrame = true
        root?.invalidate()
    }

    /** True when an operation names the composer subtree, so its layout has to be read again. */
    private fun frameTouches(ops: List<Frames.Op>, root: View): Boolean {
        val ids = HashSet<Long>()
        val stack = ArrayList<View>()
        stack.add(root)
        while (stack.isNotEmpty()) {
            val view = stack.removeAt(stack.lastIndex)
            val n = node(view)
            if (n != null) {
                ids.add(n.id)
                n.inner?.let { stack.add(it) }
            }
            if (view is ViewGroup) {
                for (i in view.childCount - 1 downTo 0) {
                    stack.add(view.getChildAt(i))
                }
            }
        }
        for (op in ops) {
            if (ids.contains(op.id) || ids.contains(op.parent)) {
                return true
            }
        }
        return false
    }

    /** The subtree whose layout follows the keyboard animation, while the guest marks one. */
    private fun subject(): View? {
        val view = morphRoot ?: return null
        return if (view.parent != null && view.width > 0) view else null
    }

    /**
     * Plays the layout change that just arrived along the keyboard animation: the subtree is laid
     * out at its new layout to read where the change ends, then every view is taken from where it
     * was to where it ends by the animation's progress.
     */
    private fun follow(root: View, before: Morph.Snapshot) {
        val existing = morph
        existing?.attach(false)
        existing?.restorePads()
        // The capture pass lays the subtree out at its end. Nothing may draw that, and it is not
        // the size the guest should hear: the blend below puts the on-screen positions back.
        capturingMorph = true
        try {
            layoutMorph(root)
            val after = Morph.capture(root)
            // The destination did not change. Put the blend that is already running back.
            if (existing != null && sameLayout(before, after)) {
                existing.attach(true)
                existing.applyPads()
                layoutMorph(root)
                root.requestLayout()
                return
            }
            // A second guest frame while the keyboard is moving only moves the destination.
            // Starting the blend over from whatever is on screen makes the composer stutter.
            val moving = if (existing != null) {
                existing.retarget(after)
                existing
            } else if (!sameLayout(before, after)) {
                morphBorn = imeFraction.coerceIn(0f, 1f)
                Morph(root, before, after)
            } else {
                null
            }
            if (moving == null) {
                morph = null
                root.requestLayout()
                return
            }
            moving.progress = morphVisual(imeFraction)
            moving.attach(true)
            moving.applyPads()
            morph = moving
            layoutMorph(root)
            root.requestLayout()
        } finally {
            capturingMorph = false
        }
    }

    /** Bounds and padding, so a color-only frame does not count as a new layout. */
    private fun sameLayout(a: Morph.Snapshot, b: Morph.Snapshot): Boolean {
        if (!a.matches(b) || a.pad.size != b.pad.size) {
            return false
        }
        for ((view, pad) in a.pad) {
            val other = b.pad[view] ?: return false
            if (!pad.contentEquals(other)) {
                return false
            }
        }
        return true
    }

    /** Lays [root] out at its current morph progress, keeping the top edge where it is. */
    private fun layoutMorph(root: View) {
        root.measure(
            View.MeasureSpec.makeMeasureSpec(root.width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
        )
        root.layout(root.left, root.top, root.right, root.top + root.measuredHeight)
    }

    /**
     * How far along the shape change should look. Zero is the layout that was on screen when the
     * change arrived, even if the keyboard fraction was already past zero.
     */
    private fun morphVisual(fraction: Float): Float {
        val span = 1f - morphBorn
        if (span <= 0.001f) {
            return 1f
        }
        return ((fraction.coerceIn(0f, 1f) - morphBorn) / span).coerceIn(0f, 1f)
    }

    /** The keyboard is about to move. A frame that arrives now blends instead of snapping. */
    fun imePrepare() {
        if (imeFraction < 0f) {
            imeFraction = 0f
        }
    }

    /** The keyboard animation's progress this frame: the layout change in flight follows it. */
    @JvmStatic
    fun imeProgress(fraction: Float) {
        imeFraction = fraction
        val moving = morph ?: return
        moving.progress = morphVisual(fraction)
        moving.applyPads()
        if (moving.progress >= 1f) {
            finishMorph()
        }
        morphRoot?.requestLayout()
    }

    /** The keyboard has stopped moving: the layout change in flight is done. */
    @JvmStatic
    fun imeEnd() {
        imeFraction = -1f
        finishMorph()
    }

    private fun finishMorph() {
        val moving = morph ?: return
        morph = null
        moving.attach(false)
        moving.restorePads()
        morphRoot?.requestLayout()
    }

    private fun container(parent: Long): ViewGroup? {
        if (parent == 0L) {
            return root
        }
        val view = VIEWS[parent] ?: return null
        val n = node(view)
        val inner = n?.inner
        if (inner != null) {
            return inner
        }
        return view as? ViewGroup
    }

    private fun insert(parent: Long, index: Long, id: Long, kind: Int, props: List<Any?>) {
        val cx: Context = activity!!
        val n = N()
        n.id = id
        n.kind = kind
        val view: View
        when (kind) {
            K_TEXT -> {
                val text = ShimmerTextView(cx)
                text.includeFontPadding = false
                view = text
            }
            K_IMAGE -> {
                val image = ImageView(cx)
                image.scaleType = ImageView.ScaleType.FIT_CENTER
                view = image
            }
            K_INPUT -> view = input(cx, n)
            K_CANVAS -> {
                view = when (find(props, "src")) {
                    "voice_dots" -> VoiceDotsView(cx).also { activeDots = it }
                    "download_spinner" -> DownloadSpinnerView(cx)
                    else -> View(cx)
                }
            }
            K_SCROLL -> view = scroll(cx, n, "horizontal" == find(props, "axis"))
            K_MEDIA -> view = if ("camera" == find(props, "src")) Scanner(cx) else View(cx)
            K_PORTAL -> {
                val flex = Flex(cx)
                flex.axis = Flex.DEPTH
                flex.justify = Flex.STRETCH
                view = flex
            }
            else -> {
                val flex = Flex(cx)
                if (kind == K_OVERLAY) {
                    flex.axis = Flex.DEPTH
                }
                view = flex
            }
        }
        view.tag = n
        view.layoutParams =
            if (kind == K_PORTAL) {
                FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                )
            } else {
                n.lp
            }
        VIEWS[id] = view
        for (i in 0 until props.size step 2) {
            prop(view, n, props[i] as String, props[i + 1])
        }
        finish(view, n)
        val into = if (kind == K_PORTAL) portalLayer else container(parent)
        if (into != null) {
            into.addView(view, Math.min(index, into.childCount.toLong()).toInt())
        }
    }

    private fun find(props: List<Any?>, name: String): Any? {
        for (i in 0 until props.size step 2) {
            if (name == props[i]) {
                return props[i + 1]
            }
        }
        return null
    }

    private fun remove(id: Long) {
        val view = VIEWS[id] ?: return
        val parent = view.parent
        if (parent is ViewGroup) {
            parent.removeView(view)
        }
        forget(view)
    }

    private fun forget(view: View) {
        frame?.drop(view)
        val n = node(view)
        if (n != null) {
            n.focusJob?.let(view::removeCallbacks)
            n.focusJob = null
            releaseScrollHold(view, n)
            unindexImageView(view, n.src)
            cancelKeyframes(view, n)
            n.layoutWatcher?.let(view::removeOnLayoutChangeListener)
            n.layoutWatcher = null
            n.panPinch?.reset()
            n.panPinch = null
            n.portalSlot?.let { slot ->
                if (PORTAL_SLOTS[slot] === view) {
                    PORTAL_SLOTS.remove(slot)
                }
            }
            VIEWS.remove(n.id)
            n.blurAnimator?.cancel()
            n.blurAnimator = null
        }
        if (view === activeDots) {
            activeDots = null
        }
        if (view is Scanner) {
            view.stop()
        }
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                forget(view.getChildAt(i))
            }
        }
    }

    private fun move(parent: Long, id: Long, index: Long) {
        val view = VIEWS[id] ?: return
        val portal = node(view)?.kind == K_PORTAL
        val into = (if (portal) portalLayer else container(parent)) ?: return
        val from = view.parent
        val transition = if (from === into) into.layoutTransition else null
        transition?.disableTransitionType(LayoutTransition.DISAPPEARING)
        if (from is ViewGroup) {
            from.removeView(view)
        }
        into.addView(view, Math.min(index, into.childCount.toLong()).toInt())
        transition?.enableTransitionType(LayoutTransition.DISAPPEARING)
    }

    private fun update(id: Long, set: List<Any?>, gone: List<String>) {
        val view = VIEWS[id] ?: return
        val n = node(view) ?: return
        for (i in 0 until set.size step 2) {
            prop(view, n, set[i] as String, set[i + 1])
        }
        for (name in gone) {
            prop(view, n, name, null)
        }
        finish(view, n)
        if (n.dirtyLayout) {
            n.dirtyLayout = false
            view.requestLayout()
        }
    }

    private fun num(value: Any?, fallback: Float): Float {
        if (value is Float) {
            return value
        }
        if (value is Long) {
            return value.toFloat()
        }
        return fallback
    }

    private fun px(dp: Float): Int {
        return Math.round(dp * density)
    }

    private fun size(value: Any?, fallback: Int): Int {
        if (value == null) {
            return fallback
        }
        val dp = num(value, -2f)
        if (dp < 0) {
            return if (dp > -1.5f) Flex.LP.FILL else Flex.LP.WRAP
        }
        return px(dp)
    }

    private fun edge(value: Any?): Int {
        return if (value == null) Flex.LP.NONE else px(num(value, 0f))
    }

    private fun alignment(value: Any?, fallback: Int): Int {
        if (value !is String) {
            return fallback
        }
        return when (value) {
            "center" -> Flex.CENTER
            "end" -> Flex.END
            "stretch" -> Flex.STRETCH
            "space-between" -> Flex.BETWEEN
            else -> Flex.START
        }
    }

    private fun flex(view: View, n: N): Flex? {
        val inner = n.inner
        if (inner != null) {
            return inner
        }
        return view as? Flex
    }

    private fun prop(view: View, n: N, name: String, value: Any?) {
        val lp = n.lp
        when (name) {
            "listen" -> {
                n.listen = if (value == null) 0 else num(value, 0f).toInt()
                n.dirtyListen = true
                n.dirtyBox = true
                return
            }
            "width" -> {
                lp.width = size(value, Flex.LP.WRAP)
                n.dirtyLayout = true
                return
            }
            "height" -> {
                lp.height = size(value, Flex.LP.WRAP)
                n.dirtyLayout = true
                return
            }
            "min_width" -> {
                lp.minWidth = if (value == null) 0 else px(num(value, 0f))
                n.dirtyLayout = true
                return
            }
            "min_height" -> {
                lp.minHeight = if (value == null) 0 else px(num(value, 0f))
                n.dirtyLayout = true
                return
            }
            "max_width" -> {
                lp.maxWidth = if (value == null) Int.MAX_VALUE else px(num(value, 0f))
                n.dirtyLayout = true
                return
            }
            "max_height" -> {
                lp.maxHeight = if (value == null) Int.MAX_VALUE else px(num(value, 0f))
                n.dirtyLayout = true
                return
            }
            "grow" -> {
                lp.grow = num(value, 0f)
                n.dirtyLayout = true
                return
            }
            "shrink" -> {
                lp.shrink = num(value, 0f)
                n.dirtyLayout = true
                return
            }
            "align_self" -> {
                lp.alignSelf = alignment(value, Flex.UNSET)
                n.dirtyLayout = true
                return
            }
            "absolute" -> {
                lp.absolute = true == value
                n.dirtyLayout = true
                return
            }
            "top" -> {
                lp.top = edge(value)
                n.dirtyLayout = true
                return
            }
            "left" -> {
                lp.left = edge(value)
                n.dirtyLayout = true
                return
            }
            "right" -> {
                lp.right = edge(value)
                n.dirtyLayout = true
                return
            }
            "bottom" -> {
                lp.bottom = edge(value)
                n.dirtyLayout = true
                return
            }
            "axis" -> {
                val f = flex(view, n)
                if (f != null && n.kind != K_OVERLAY) {
                    f.axis =
                        if ("horizontal" == value) {
                            Flex.HORIZONTAL
                        } else if ("depth" == value) {
                            Flex.DEPTH
                        } else {
                            Flex.VERTICAL
                        }
                    n.dirtyLayout = true
                }
                return
            }
            "gap" -> {
                val g = flex(view, n)
                if (g != null) {
                    g.gap = if (value == null) 0 else px(num(value, 0f))
                    n.dirtyLayout = true
                }
                return
            }
            "align" -> {
                val a = flex(view, n)
                if (a != null) {
                    a.align = alignment(value, Flex.STRETCH)
                    n.dirtyLayout = true
                }
                if (view is TextView) {
                    n.dirtyText = true
                }
                return
            }
            "justify" -> {
                val j = flex(view, n)
                if (j != null) {
                    j.justify = alignment(value, Flex.START)
                    n.dirtyLayout = true
                }
                return
            }
            "padding" -> {
                n.pad[0] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_h" -> {
                n.pad[1] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_v" -> {
                n.pad[2] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_left" -> {
                n.pad[3] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_top" -> {
                n.pad[4] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_right" -> {
                n.pad[5] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "padding_bottom" -> {
                n.pad[6] = if (value == null) -1 else px(num(value, 0f))
                n.dirtyPad = true
                return
            }
            "background" -> {
                n.background = value as? Int
                n.dirtyBox = true
                return
            }
            "radius" -> {
                n.radius = if (value == null) 0f else px(num(value, 0f)).toFloat()
                n.dirtyBox = true
                return
            }
            "flat_bottom" -> {
                n.flatBottom = value == true
                n.dirtyBox = true
                return
            }
            "border_width" -> {
                n.borderWidth = if (value == null) 0f else px(num(value, 0f)).toFloat()
                n.dirtyBox = true
                return
            }
            "border_color" -> {
                n.borderColor = value as? Int
                n.dirtyBox = true
                return
            }
            "press" -> {
                n.press = value as? Int
                n.dirtyBox = true
                return
            }
            "clip" -> {
                n.clip = true == value
                n.dirtyBox = true
                return
            }
            "goal_border" -> {
                n.goal = true == value
                n.dirtyBox = true
                return
            }
            "opacity" -> {
                view.alpha = if (value == null) 1f else num(value, 1f)
                return
            }
            // Leyline's native view-motion output writes these Android properties from
            // float-valued records. Translation values are dp; the remaining values are
            // Android scale, rotation-degree, and alpha values.
            "translate_x" -> {
                view.translationX = if (value == null) 0f else px(num(value, 0f)).toFloat()
                return
            }
            "scale_factor" -> {
                val scale = if (value == null) 1f else num(value, 1f)
                view.scaleX = scale
                view.scaleY = scale
                return
            }
            "scale_x" -> {
                view.scaleX = if (value == null) 1f else num(value, 1f)
                return
            }
            "scale_y" -> {
                view.scaleY = if (value == null) 1f else num(value, 1f)
                return
            }
            "rotation" -> {
                view.rotation = if (value == null) 0f else num(value, 0f)
                return
            }
            "blur" -> {
                applyBlur(view, n, if (value == null) 0f else num(value, 0f).coerceAtLeast(0f))
                return
            }
            "hidden" -> {
                view.visibility = if (true == value) View.GONE else View.VISIBLE
                return
            }
            "appear" -> {
                if (value == null) {
                    n.appeared = false
                    return
                }
                if (!n.appeared) {
                    n.appeared = true
                    if (motionReduced) {
                        view.alpha = 1f
                        view.scaleX = 1f
                        view.scaleY = 1f
                    } else {
                        view.alpha = 0f
                        view.scaleX = APPEAR_FROM
                        view.scaleY = APPEAR_FROM
                        view.animate().alpha(1f).scaleX(1f).scaleY(1f).setDuration(ARRIVE_MS).start()
                    }
                }
                return
            }
            "animate_rows" -> {
                if (view is Flex && value == false) {
                    view.layoutTransition = null
                    view.rows = null
                } else if (view is Flex && view.rows == null && (true == value || value is Number)) {
                    val transition = LayoutTransition()
                    transition.disableTransitionType(LayoutTransition.APPEARING)
                    transition.disableTransitionType(LayoutTransition.CHANGE_APPEARING)
                    transition.disableTransitionType(LayoutTransition.CHANGE_DISAPPEARING)
                    view.layoutTransition = transition
                    view.rows = Rows(if (value is Number) num(value, 0f).toInt() else MOST_ARRIVED)
                }
                return
            }
            "enter" -> {
                if (!n.appeared) {
                    n.appeared = true
                    if (motionReduced) {
                        view.alpha = 1f
                        view.translationX = 0f
                    } else {
                        view.alpha = 0f
                        view.translationX = px(num(value, 0f)).toFloat()
                        view.animate()
                            .alpha(1f)
                            .translationX(0f)
                            .setDuration(ARRIVE_MS)
                            .setInterpolator(ENTER)
                            .start()
                    }
                }
                return
            }
            "sheet" -> {
                if (view is Flex && view.sheet == null) {
                    view.sheet = Sheet(view, n.id)
                }
                return
            }
            "closing" -> {
                if (view is Flex && value == true) {
                    view.sheet?.close()
                }
                return
            }
            "drawer" -> {
                frame?.layer(view, num(value, 0f) > 0.5f)
                return
            }
            "page" -> {
                if (value != null) {
                    frame?.page(view, num(value, 0f), n.internal)
                }
                return
            }
            "internal" -> {
                n.internal = (value as? Number)?.toInt() ?: 0
                return
            }
            "swipe_back" -> {
                frame?.swipeBack(view, num(value, 0f) > 0.5f)
                return
            }
            "peek" -> {
                frame?.peek(view, value != null)
                return
            }
            "translate_y" -> {
                view.translationY = if (value == null) 0f else px(num(value, 0f)).toFloat()
                return
            }
            "label" -> {
                val words = value as? String
                if (view is EditText) {
                    view.accessibilityDelegate = if (words == null) null else object : View.AccessibilityDelegate() {
                        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                            super.onInitializeAccessibilityNodeInfo(host, info)
                            info.hintText = words
                        }
                    }
                } else {
                    view.contentDescription = words
                }
                return
            }
            "live" -> {
                view.accessibilityLiveRegion = if (true == value) {
                    View.ACCESSIBILITY_LIVE_REGION_POLITE
                } else {
                    View.ACCESSIBILITY_LIVE_REGION_NONE
                }
                return
            }
            "portal_slot" -> {
                n.portalSlot?.let { slot ->
                    if (PORTAL_SLOTS[slot] === view) {
                        PORTAL_SLOTS.remove(slot)
                    }
                }
                val slot = (value as? Number)?.toInt()
                n.portalSlot = slot
                if (slot != null) {
                    PORTAL_SLOTS[slot] = view
                }
                return
            }
            "portal_x", "portal_y", "portal_w", "portal_h", "portal_radius", "portal_visible" -> {
                portalProp(view, n, name, value)
                return
            }
            "keyframes" -> {
                applyKeyframes(view, n, value as? String)
                return
            }
            "motion_declare" -> {
                n.motionDeclare = value as? String
                watchLayout(view, n)
                return
            }
            "motion_name" -> {
                n.motionName = value as? String
                watchLayout(view, n)
                return
            }
            "morph" -> {
                n.morph = value == true
                if (n.morph) {
                    morphRoot = view
                } else if (morphRoot === view) {
                    finishMorph()
                    morphRoot = null
                }
                return
            }
            else -> {}
        }
        if (view is VoiceDotsView) {
            if (name == "tint") (value as? Int)?.let { view.setTint(it) }
        } else if (view is DownloadSpinnerView) {
            when (name) {
                "progress" -> view.setProgress(num(value, 2f))
                "tint" -> (value as? Int)?.let { view.setActive(it) }
                "track" -> (value as? Int)?.let { view.setTrack(it) }
                "glyph" -> (value as? Int)?.let { view.setGlyph(it) }
            }
        } else if (view is TextView) {
            textProp(view, n, name, value)
        } else if (view is ImageView) {
            imageProp(view, n, name, value)
        } else if (n.inner != null) {
            scrollProp(view, n, name, value)
        }
    }

    /** Positions a portal slot's view from its slot rectangle in dp. */
    private fun portalProp(view: View, n: N, name: String, value: Any?) {
        val lp =
            view.layoutParams as? FrameLayout.LayoutParams
                ?: FrameLayout.LayoutParams(
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                    FrameLayout.LayoutParams.WRAP_CONTENT,
                )
        when (name) {
            "portal_x" -> lp.leftMargin = px(if (value == null) 0f else num(value, 0f))
            "portal_y" -> lp.topMargin = px(if (value == null) 0f else num(value, 0f))
            "portal_w" -> {
                val width = if (value == null) -1f else num(value, -1f)
                lp.width =
                    if (width < 0f) FrameLayout.LayoutParams.MATCH_PARENT else px(width)
            }
            "portal_h" -> {
                val height = if (value == null) -1f else num(value, -1f)
                lp.height =
                    if (height < 0f) FrameLayout.LayoutParams.MATCH_PARENT else px(height)
            }
            "portal_radius" -> {
                n.portalOutlineRadius = if (value == null) 0f else px(num(value, 0f)).toFloat()
                view.clipToOutline = n.portalOutlineRadius > 0f
                if (n.portalOutlineRadius > 0f) {
                    view.outlineProvider =
                        object : ViewOutlineProvider() {
                            override fun getOutline(v: View, outline: Outline) {
                                outline.setRoundRect(0, 0, v.width, v.height, n.portalOutlineRadius)
                            }
                        }
                }
            }
            "portal_visible" -> {
                view.visibility = if (value == null || true == value) View.VISIBLE else View.GONE
            }
        }
        view.layoutParams = lp
        view.requestLayout()
    }

    /** Schedules the view's keyframe animations from its `keyframes` property text. */
    private fun applyKeyframes(view: View, n: N, text: String?) {
        cancelKeyframes(view, n)
        n.keyframesText = text
        if (text.isNullOrBlank()) {
            return
        }
        val runners = n.keyframeRunners ?: HashMap<Int, KeyframesRunner>().also { n.keyframeRunners = it }
        for (line in text.split(';')) {
            val parts = line.trim().split(WHITESPACE)
            if (parts.size < 5) {
                continue
            }
            val property = motionPropertyId(parts[0]) ?: continue
            val delay = parts[1].toLongOrNull() ?: 0L
            val speed = (parts[2].toFloatOrNull() ?: 1f).let { if (it > 0f) it else 1f }
            val flags = parts[3].toIntOrNull() ?: 1
            val values = parts[4].split(',').mapNotNull { it.toFloatOrNull() }.toFloatArray()
            if (values.isEmpty()) {
                continue
            }
            // A later keyframe already at the property's value splits the schedule there: the
            // matched value shows at once and the rest runs from that keyframe.
            var from = 0
            val current = motionProperty(view, property)
            for (i in 1 until values.size) {
                if (kotlin.math.abs(values[i] - current) < 0.0005f) {
                    from = i
                    break
                }
            }
            if (from > 0) {
                applyMotionProperty(view, property, values[from])
            }
            val segment = values.copyOfRange(from, values.size)
            runners[property]?.cancel()
            if (segment.size < 2) {
                applyMotionProperty(view, property, segment[0])
                continue
            }
            val runner =
                KeyframesRunner(view, property, segment, delay, flags, speed) { v, id, value ->
                    applyMotionProperty(v, id, value)
                }
            runners[property] = runner
            runner.start()
        }
    }

    private fun cancelKeyframes(view: View, n: N) {
        val runners = n.keyframeRunners ?: return
        for (runner in runners.values) {
            runner.cancel()
        }
        runners.clear()
    }

    private fun motionPropertyId(name: String): Int? =
        when (name) {
            "translate_x" -> 1
            "translate_y" -> 2
            "scale_factor" -> 3
            "scale_x" -> 4
            "scale_y" -> 5
            "rotation" -> 6
            "opacity" -> 7
            else -> null
        }

    /** Writes one of the seven directly animated view properties. */
    private fun applyMotionProperty(view: View, property: Int, value: Float) {
        when (property) {
            1 -> view.translationX = px(value).toFloat()
            2 -> view.translationY = px(value).toFloat()
            3 -> {
                view.scaleX = value
                view.scaleY = value
            }
            4 -> view.scaleX = value
            5 -> view.scaleY = value
            6 -> view.rotation = value
            7 -> view.alpha = value
        }
    }

    /** Reads one of the seven directly animated view properties. */
    private fun motionProperty(view: View, property: Int): Float =
        when (property) {
            1 -> view.translationX / density
            2 -> view.translationY / density
            3 -> view.scaleX
            4 -> view.scaleX
            5 -> view.scaleY
            6 -> view.rotation
            7 -> view.alpha
            else -> 0f
        }

    /** Starts reporting a declared motion view's layout and size to the guest. */
    private fun watchLayout(view: View, n: N) {
        n.layoutWatcher?.let(view::removeOnLayoutChangeListener)
        n.layoutWatcher = null
        n.layoutSample = null
        n.sizeSample = null
        if (n.motionDeclare == null || n.motionName == null) return
        val watcher = View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> reportLayout(view, n) }
        n.layoutWatcher = watcher
        view.addOnLayoutChangeListener(watcher)
        if (view.isLaidOut) {
            reportLayout(view, n)
        }
    }

    /** Sends the guest a declared motion view's layout and, when it changed, its size, in dp. */
    private fun reportLayout(view: View, n: N) {
        val name = n.motionName ?: return
        if (!view.isAttachedToWindow) {
            return
        }
        val width = view.width / density
        val height = view.height / density
        if (capturingMorph || morph?.root === view) {
            // The morph reports its own last layout when it settles. The capture pass is the end
            // layout, which is not on screen yet.
            return
        }
        val cached = n.sizeSample
        if (cached == null || cached[0] != width || cached[1] != height) {
            val size = floatArrayOf(width, height)
            n.sizeSample = size
            sendSample(n.id, SIZE_SAMPLE, name, size)
        }
        if (n.motionDeclare == "size") return
        val parent = view.parent as? View
        val parentWidth = parent?.width ?: 0
        val parentHeight = parent?.height ?: 0
        val layout =
            floatArrayOf(
                view.x / density,
                view.y / density,
                view.width / density,
                view.height / density,
                view.left / density,
                view.top / density,
                parentWidth / density,
                parentHeight / density,
            )
        if (!layout.contentEquals(n.layoutSample)) {
            n.layoutSample = layout
            sendSample(n.id, LAYOUT_SAMPLE, name, layout)
        }
    }

    private fun applyBlur(view: View, n: N, targetDp: Float) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            n.blurDp = targetDp
            return
        }
        val from = n.blurDp
        if (kotlin.math.abs(from - targetDp) < 0.05f) {
            return
        }
        n.blurAnimator?.cancel()
        n.blurAnimator = null
        if (motionReduced || !ValueAnimator.areAnimatorsEnabled()) {
            n.blurDp = targetDp
            setBlurRadius(view, targetDp)
            return
        }
        val animator = ValueAnimator.ofFloat(from, targetDp)
        animator.duration = 240L
        animator.interpolator = ENTER
        animator.addUpdateListener { anim ->
            val current = anim.animatedValue as Float
            n.blurDp = current
            setBlurRadius(view, current)
        }
        n.blurAnimator = animator
        animator.start()
    }

    private fun setBlurRadius(view: View, radiusDp: Float) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return
        }
        val radiusPx = radiusDp * density
        if (radiusPx < 0.5f) {
            view.setRenderEffect(null)
        } else {
            view.setRenderEffect(
                RenderEffect.createBlurEffect(radiusPx, radiusPx, Shader.TileMode.CLAMP)
            )
        }
    }

    private fun textProp(view: TextView, n: N, name: String, value: Any?) {
        when (name) {
            "text" -> {
                n.text = value as? String ?: ""
                n.dirtyText = true
            }
            "runs" -> {
                n.runs = value as? String
                n.dirtyText = true
            }
            "links" -> {
                n.links = value as? String
                n.dirtyText = true
            }
            "link_color" -> {
                n.linkColor = value as? Int
                n.dirtyText = true
            }
            "code_background" -> {
                n.codeBackground = value as? Int
                n.dirtyText = true
            }
            "muted_color" -> {
                n.mutedColor = value as? Int
                n.dirtyText = true
            }
            "quote_color" -> {
                n.quoteColor = value as? Int
                n.dirtyText = true
            }
            "chip_radius" -> {
                n.chipRadius = px(num(value, 0f)).toFloat()
                n.dirtyText = true
            }
            "foreground" -> view.setTextColor(if (value is Int) value else view.textColors.defaultColor)
            "shimmer" -> {
                if (view is ShimmerTextView) {
                    view.setShimmer(true == value)
                }
            }
            "shimmer_highlight" -> {
                if (view is ShimmerTextView && value is Int) {
                    view.setShimmerHighlight(value)
                }
            }
            "shimmer_fallback" -> {
                if (view is ShimmerTextView && value is Int) {
                    view.setShimmerFallback(value)
                }
            }
            "caret_color" -> {
                if (view is EditText && value is Int) {
                    caret(view, value)
                }
            }
            "placeholder" -> {
                n.hint = value as? String
                hint(view, n)
            }
            "placeholder_italic" -> {
                n.hintItalic = true == value
                hint(view, n)
            }
            "placeholder_color" -> {
                if (value is Int) {
                    view.setHintTextColor(value)
                }
            }
            "font_size" -> view.setTextSize(TypedValue.COMPLEX_UNIT_DIP, num(value, 14f))
            "font_weight" -> {
                val bold = num(value, 400f) >= 600f
                view.setTypeface(view.typeface, if (bold) Typeface.BOLD else Typeface.NORMAL)
                if (!bold) {
                    view.typeface = Typeface.create(view.typeface, Typeface.NORMAL)
                }
            }
            "font_family" -> view.typeface = if ("mono" == value) Typeface.MONOSPACE else Typeface.DEFAULT
            "max_lines" -> {
                n.maxLines = if (value == null) 0 else num(value, 0f).toInt()
                if (view is EditText) {
                    n.dirtyInput = true
                } else if (n.maxLines > 0) {
                    view.maxLines = n.maxLines
                    view.ellipsize = TextUtils.TruncateAt.END
                } else {
                    view.maxLines = Int.MAX_VALUE
                    view.ellipsize = null
                }
            }
            "line_height" -> {
                if (value != null) {
                    view.setLineHeight(px(num(value, 0f)))
                }
            }
            "text_align" ->
                view.gravity =
                    if ("center" == value) {
                        Gravity.CENTER_HORIZONTAL
                    } else if ("end" == value) {
                        Gravity.END
                    } else {
                        Gravity.START
                    }
            "selectable" -> {
                val want = true == value
                if (want != n.selectable) {
                    n.selectable = want
                    view.setTextIsSelectable(want)
                    n.dirtyText = true
                    n.dirtyListen = true
                }
            }
            "value" -> {
                n.value = value as? String ?: ""
                n.dirtyInput = true
            }
            "value_seq" -> {
                val seq = num(value, 0f).toLong()
                if (seq != n.valueSeq) {
                    n.valueSeq = seq
                    n.applying = true
                }
                n.dirtyInput = true
            }
            "multiline" -> {
                n.multiline = true == value
                n.dirtyInput = true
            }
            "input" -> {
                n.inputKind = value as? String ?: "text"
                n.dirtyInput = true
            }
            "action" -> {
                val keep = view.imeOptions and EditorInfo.IME_MASK_ACTION.inv()
                view.imeOptions = action(value) or keep
            }
            "focused" -> {
                val want = true == value
                if (want != n.focused) {
                    n.focused = want
                    focus(view, n, want)
                }
            }
            else -> {}
        }
    }

    private fun action(value: Any?): Int {
        if (value !is String) {
            return EditorInfo.IME_ACTION_UNSPECIFIED
        }
        return when (value) {
            "send" -> EditorInfo.IME_ACTION_SEND
            "go" -> EditorInfo.IME_ACTION_GO
            "search" -> EditorInfo.IME_ACTION_SEARCH
            "next" -> EditorInfo.IME_ACTION_NEXT
            else -> EditorInfo.IME_ACTION_DONE
        }
    }

    private fun focus(view: View, n: N, want: Boolean) {
        // A posted focus must not outlive the wish for it: shutting the composer clears this,
        // so the keyboard cannot rise again after the screen has closed.
        n.focusJob?.let { view.removeCallbacks(it) }
        n.focusJob = null
        if (want) {
            val job = Runnable {
                n.focusJob = null
                if (n.focused && view.isAttachedToWindow && view.requestFocus()) {
                    showKeyboard(view)
                }
            }
            n.focusJob = job
            view.post(job)
        } else {
            if (view.hasFocus()) {
                val visible =
                    view.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true
                view.windowInsetsController?.hide(WindowInsets.Type.ime())
                if (!visible) {
                    view.clearFocus()
                }
            }
        }
    }

    private fun unindexImageView(view: View, src: String?) {
        if (src == null) {
            return
        }
        val views = IMAGE_VIEWS[src] ?: return
        views.remove(view)
        if (views.isEmpty()) {
            IMAGE_VIEWS.remove(src)
        }
    }

    private fun imageProp(view: View, n: N, name: String, value: Any?) {
        when (name) {
            "src" -> {
                val next = value as? String
                if (n.src != next) {
                    unindexImageView(view, n.src)
                    n.src = next
                    if (next != null) {
                        IMAGE_VIEWS.getOrPut(next) { LinkedHashSet() }.add(view)
                    }
                }
                n.dirtyImage = true
            }
            "tint" -> {
                n.tint = value as? Int
                n.dirtyImage = true
            }
            "fit" -> {
                n.fit = value as? String
                n.dirtyImage = true
            }
            else -> {}
        }
    }

    private fun scrollProp(view: View, n: N, name: String, value: Any?) {
        when (name) {
            "scroll_hold" -> {
                val dp = (value as? Number)?.toFloat()
                val offset = dp?.takeIf { it.isFinite() && it >= 0f }?.let(::px)
                if (offset == null || offset < 0) {
                    releaseScrollHold(view, n)
                } else {
                    setScrollHold(view, n, offset)
                }
            }
            "stick_bottom" -> {
                val stick = true == value
                if (stick && n.unstuck) {
                    n.atBottom = false
                }
                n.stick = stick
                n.unstuck = !stick
            }
            "scroll_end" -> {
                val token = num(value, 0f).toLong()
                if (token != n.scrollEnd) {
                    val first = n.scrollEnd == Long.MIN_VALUE
                    n.scrollEnd = token
                    n.unstuck = false
                    if (!first || n.stick) {
                        n.atBottom = true
                        // Pinned at once, in the same pass that grew the list: a smooth scroll
                        // here fights the pin and the new row's rise, which reads as a jitter.
                        view.post { toBottom(view, n) }
                    }
                }
            }
            else -> {}
        }
    }

    /**
     * Scroll hold: a port of Leyline's `rh.n1` (`com.discord.nativeapp.leyline` scroll-lock holder).
     *
     * The native motion host publishes, per view, either a dp offset to hold the scroll container
     * at, or a negative value that releases the hold. The holder keeps the target offset (`b`), the
     * last applied offset (`c`), a busy flag while it corrects (`d`), the saved overscroll mode
     * (`e`), and a pre-draw listener (`s0`) that re-checks the offset before every draw.
     */
    private fun setScrollHold(view: View, n: N, offset: Int) {
        val target = n.scrollHost ?: return
        if (n.scrollHoldAttachListener == null) {
            val listener = object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(attached: View) {
                    if (n.scrollHoldTarget >= 0) applyScrollHold(target, n)
                }

                override fun onViewDetachedFromWindow(detached: View) {
                    releaseScrollHold(view, n)
                }
            }
            n.scrollHoldAttachListener = listener
            view.addOnAttachStateChangeListener(listener)
        }
        n.scrollHoldTarget = offset
        if (view.isAttachedToWindow) applyScrollHold(target, n)
    }

    /** `n1.b()`: a hold target is set. */
    private fun scrollHoldActive(n: N): Boolean = n.scrollHoldTarget >= 0

    /** `n1.c()`: the scroll container's current offset. */
    private fun scrollOffsetOf(target: ViewGroup): Int =
        when (target) {
            is HorizontalScrollView -> target.scrollX
            is ScrollView -> target.scrollY
            else -> 0
        }

    /** `n1.d()`: applies the delta from the current offset to the target offset and records it. */
    private fun correctScrollHold(target: ViewGroup, n: N) {
        n.scrollHoldBusy = true
        try {
            val delta = n.scrollHoldTarget - scrollOffsetOf(target)
            if (target is HorizontalScrollView) {
                target.scrollBy(delta, 0)
            } else if (target is ScrollView) {
                target.scrollBy(0, delta)
            }
        } finally {
            n.scrollHoldBusy = false
        }
        n.scrollHoldLast = scrollOffsetOf(target)
    }

    /** `n1.e()`: pre-draw check; corrects only when the offset drifted from the hold target. */
    private fun recheckScrollHold(target: ViewGroup, n: N) {
        if (!scrollHoldActive(n)) {
            return
        }
        if (scrollOffsetOf(target) != n.scrollHoldTarget) {
            correctScrollHold(target, n)
        }
    }

    /**
     * `n1.f()`: stops any scroll motion the container is running. The holder is marked busy while
     * it runs so the container's own scrollTo guard lets the stop through, exactly as `n1.f` sets
     * its `d` flag for the two `smoothScrollBy(0, 0)` calls and clears it after.
     */
    private fun stopScrollMotion(target: ViewGroup, n: N) {
        n.scrollHoldBusy = true
        try {
            if (target is HorizontalScrollView) {
                target.smoothScrollBy(0, 0)
                target.smoothScrollBy(0, 0)
            } else if (target is ScrollView) {
                target.smoothScrollBy(0, 0)
                target.smoothScrollBy(0, 0)
            }
        } finally {
            n.scrollHoldBusy = false
        }
    }

    private fun applyScrollHold(target: ViewGroup, n: N) {
        val offset = n.scrollHoldTarget
        if (offset < 0) {
            return
        }
        if (n.scrollHoldListener == null) {
            n.scrollHoldOverScrollMode = target.overScrollMode
            target.overScrollMode = View.OVER_SCROLL_NEVER
            val observer = target.viewTreeObserver
            val listener = android.view.ViewTreeObserver.OnPreDrawListener {
                recheckScrollHold(target, n)
                true
            }
            observer.addOnPreDrawListener(listener)
            n.scrollHoldObserver = observer
            n.scrollHoldListener = listener
        }
        n.adjustingScrollHold = true
        try {
            stopScrollMotion(target, n)
        } finally {
            n.adjustingScrollHold = false
        }
        n.adjustingScrollHold = true
        try {
            correctScrollHold(target, n)
        } finally {
            n.adjustingScrollHold = false
        }
    }

    private fun releaseScrollHold(view: View, n: N) {
        val target = n.scrollHost
        n.scrollHoldAttachListener?.let(view::removeOnAttachStateChangeListener)
        n.scrollHoldAttachListener = null
        if (!scrollHoldActive(n)) {
            return
        }
        n.scrollHoldTarget = -1
        n.scrollHoldLast = -1
        if (target != null) {
            n.scrollHoldOverScrollMode?.let { target.overScrollMode = it }
        }
        val observer = n.scrollHoldObserver
        val listener = n.scrollHoldListener
        if (observer != null && listener != null && observer.isAlive) {
            observer.removeOnPreDrawListener(listener)
        }
        n.scrollHoldObserver = null
        n.scrollHoldListener = null
        if (target != null) {
            n.adjustingScrollHold = true
            try {
                stopScrollMotion(target, n)
            } finally {
                n.adjustingScrollHold = false
            }
        }
        n.scrollHoldOverScrollMode = null
    }

    private fun finish(view: View, n: N) {
        if (n.dirtyPad) {
            n.dirtyPad = false
            val all = Math.max(0, n.pad[0])
            val h = if (n.pad[1] >= 0) n.pad[1] else all
            val v = if (n.pad[2] >= 0) n.pad[2] else all
            val target: View = n.inner ?: view
            target.setPadding(
                if (n.pad[3] >= 0) n.pad[3] else h,
                if (n.pad[4] >= 0) n.pad[4] else v,
                if (n.pad[5] >= 0) n.pad[5] else h,
                if (n.pad[6] >= 0) n.pad[6] else v
            )
        }
        if (n.dirtyListen) {
            n.dirtyListen = false
            listen(view, n)
        }
        if (n.dirtyBox) {
            n.dirtyBox = false
            box(view, n)
        }
        if (n.dirtyInput && view is EditText) {
            n.dirtyInput = false
            inputState(view, n)
            n.dirtyText = true
        }
        if (n.dirtyText && view is EditText) {
            n.dirtyText = false
            chips(view, n)
            relayoutNow(view)
        }
        if (n.dirtyText && view is TextView && view !is EditText) {
            n.dirtyText = false
            spans(view, n)
        }
        if (n.dirtyImage && view is ImageView) {
            n.dirtyImage = false
            picture(view, n)
        }
    }

    private fun listen(view: View, n: N) {
        val id = n.id
        val keepSelect = view is TextView && view !is EditText && n.selectable
        if ((n.listen and L_ACTIVATE) != 0) {
            view.setOnClickListener { send(id, ACTIVATE, null, 0f, 0f) }
        } else if (view !is EditText && !keepSelect) {
            view.setOnClickListener(null)
            view.isClickable = false
        }
        if ((n.listen and L_KEY) != 0 && view !is EditText) {
            view.setOnLongClickListener {
                send(id, LONG, null, 0f, 0f)
                true
            }
        } else if (view !is EditText && !keepSelect) {
            view.setOnLongClickListener(null)
            view.isLongClickable = false
        }
        val listenPointer = (n.listen and L_POINTER) != 0
        val listenPointerMove = (n.listen and L_POINTER_MOVE) != 0
        n.panPinch?.reset()
        n.panPinch = null
        val listenPan = (n.listen and L_PAN) != 0
        val listenPinch = (n.listen and L_PINCH) != 0
        if ((listenPan || listenPinch) && view !is EditText) {
            view.isClickable = true
            n.panPinch =
                PanPinch(
                    view.context,
                    id,
                    listenPan,
                    listenPinch,
                    listenPointer,
                    listenPointerMove,
                    density,
                )
            view.setOnTouchListener(n.panPinch)
        } else if ((listenPointer || listenPointerMove) && view !is EditText) {
            view.isClickable = true
            view.setOnTouchListener { _, event ->
                when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        if (listenPointer) send(id, PRESS, null, event.x / density, event.y / density)
                    }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        if (listenPointer) send(id, RELEASE, null, event.x / density, event.y / density)
                    }
                    MotionEvent.ACTION_MOVE -> {
                        if (listenPointerMove) {
                            send(id, POINTER_MOVE, null, event.x / density, event.y / density)
                        }
                    }
                }
                false
            }
        } else if (view !is EditText) {
            view.setOnTouchListener(null)
        }
        if (view is TextView && view !is EditText && !n.links.isNullOrEmpty()) {
            n.dirtyText = true
        }
    }

    private fun round(shape: GradientDrawable, n: N) {
        if (n.flatBottom) {
            val r = n.radius
            shape.cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
        } else {
            shape.cornerRadius = n.radius
        }
    }

    private fun box(view: View, n: N) {
        val pressable =
            (n.listen and L_ACTIVATE) != 0 || (n.listen and L_KEY) != 0 ||
                (n.listen and L_POINTER) != 0
        var content: Drawable? = null
        if (n.background != null || n.borderColor != null) {
            val shape = GradientDrawable()
            shape.setColor(n.background ?: Color.TRANSPARENT)
            round(shape, n)
            val borderColor = n.borderColor
            if (borderColor != null && n.borderWidth > 0) {
                shape.setStroke(Math.round(n.borderWidth), borderColor)
            }
            content = shape
        }
        val press = n.press
        if (pressable && press != null && view !is EditText) {
            val mask = GradientDrawable()
            mask.setColor(Color.WHITE)
            round(mask, n)
            view.background = RippleDrawable(ColorStateList.valueOf(press), content, mask)
        } else if (content != null) {
            view.background = content
        } else {
            view.background = null
        }
        if (n.clip && n.radius > 0) {
            val r = n.radius
            val flatBottom = n.flatBottom
            view.outlineProvider = object : ViewOutlineProvider() {
                override fun getOutline(v: View, outline: Outline) {
                    if (v.width > 0 && v.height > 0) {
                        if (flatBottom) {
                            outline.setRoundRect(0, 0, v.width, v.height + Math.round(r), r)
                        } else {
                            outline.setRoundRect(0, 0, v.width, v.height, r)
                        }
                    }
                }
            }
            view.clipToOutline = true
        } else {
            view.outlineProvider = ViewOutlineProvider.BACKGROUND
            view.clipToOutline = false
        }
        val border = view.foreground
        if (n.goal) {
            if (border !is GoalBorder || border.radius != n.radius) {
                view.foreground = GoalBorder(n.radius, view.resources.displayMetrics.density)
            }
        } else if (border is GoalBorder) {
            view.foreground = null
        }
    }

    private fun snapParagraph(text: String, rawStart: Int, rawEnd: Int): Pair<Int, Int> {
        val len = text.length
        var s = rawStart.coerceIn(0, len)
        var e = rawEnd.coerceIn(s, len)
        while (s > 0 && text[s - 1] != '\n') {
            s--
        }
        if (e < len && (e == s || text[e - 1] != '\n')) {
            val next = text.indexOf('\n', e)
            e = if (next >= 0) next + 1 else len
        }
        return Pair(s, e)
    }

    private fun spans(view: TextView, n: N) {
        val text = n.text ?: ""
        val runs = n.runs
        val reportLinks = (n.listen and L_TEXT) != 0
        val key =
            buildString {
                append(text)
                append('\u0000')
                append(runs ?: "")
                append('\u0000')
                append(n.links ?: "")
                append('\u0000')
                append(n.linkColor)
                append(',')
                append(n.codeBackground)
                append(',')
                append(n.mutedColor)
                append(',')
                append(n.quoteColor)
                append(',')
                append(n.chipRadius)
                append(',')
                append(n.selectable)
                append(',')
                append(reportLinks)
            }
        if (key == n.lastTextKey) {
            return
        }
        n.lastTextKey = key
        if (runs == null || runs.isEmpty()) {
            if (n.selectable) {
                view.setText(text, TextView.BufferType.SPANNABLE)
                view.movementMethod = ArrowKeyMovementMethod.getInstance()
            } else {
                view.text = text
                view.movementMethod = null
            }
            return
        }
        val spannable = SpannableString(text)
        val links: List<String> = n.links?.split("\n") ?: emptyList()
        var link = 0
        var clickable = false
        val len = text.length
        for (run in runs.split(";")) {
            val parts = run.split(",")
            if (parts.size < 3) {
                continue
            }
            val start: Int
            val end: Int
            val style: Int
            try {
                start = Math.max(0, Math.min(len, parts[0].toInt()))
                end = Math.max(start, Math.min(len, parts[1].toInt()))
                style = parts[2].toInt()
            } catch (bad: NumberFormatException) {
                continue
            }
            if (start >= end) {
                continue
            }
            val flags = Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
            if ((style and QUOTE) != 0) {
                val (pStart, pEnd) = snapParagraph(text, start, end)
                if (pEnd > pStart) {
                    val stripeColor = n.quoteColor ?: Color.GRAY
                    spannable.setSpan(
                        QuoteSpan(stripeColor, px(2.5f), px(12f)),
                        pStart,
                        pEnd,
                        flags,
                    )
                }
            }
            if ((style and MARGIN) != 0 && parts.size >= 5) {
                val firstDp = parts[3].toFloatOrNull()
                val restDp = parts[4].toFloatOrNull()
                if (firstDp != null && restDp != null) {
                    val (pStart, pEnd) = snapParagraph(text, start, end)
                    if (pEnd > pStart) {
                        spannable.setSpan(
                            LeadingMarginSpan.Standard(px(firstDp), px(restDp)),
                            pStart,
                            pEnd,
                            flags,
                        )
                    }
                }
            }
            if ((style and SCALE) != 0 && parts.size >= 4) {
                val pct = parts[3].toIntOrNull()
                if (pct != null && pct > 0) {
                    spannable.setSpan(RelativeSizeSpan(pct / 100f), start, end, flags)
                }
            }
            if ((style and MUTED) != 0) {
                val muted = n.mutedColor
                if (muted != null) {
                    spannable.setSpan(ForegroundColorSpan(muted), start, end, flags)
                }
            }
            if ((style and 1) != 0) {
                spannable.setSpan(StyleSpan(Typeface.BOLD), start, end, flags)
            }
            if ((style and 2) != 0) {
                spannable.setSpan(StyleSpan(Typeface.ITALIC), start, end, flags)
            }
            if ((style and 4) != 0) {
                spannable.setSpan(TypefaceSpan("monospace"), start, end, flags)
                spannable.setSpan(RelativeSizeSpan(0.92f), start, end, flags)
                val codeBackground = n.codeBackground
                if (codeBackground != null) {
                    spannable.setSpan(BackgroundColorSpan(codeBackground), start, end, flags)
                }
            }
            if ((style and 16) != 0) {
                spannable.setSpan(StrikethroughSpan(), start, end, flags)
            }
            if ((style and CHIP) != 0) {
                val colors = chipColors(parts)
                if (colors != null) {
                    val chip = ChipSpan(colors.first, colors.second, n.chipRadius, n.chipRadius / 2f)
                    spannable.setSpan(chip, start, end, flags)
                }
            }
            if ((style and 8) != 0) {
                val url = if (link < links.size) links[link] else ""
                link++
                val color = n.linkColor
                val id = n.id
                spannable.setSpan(
                    object : ClickableSpan() {
                        override fun onClick(widget: View) {
                            if (reportLinks) {
                                send(id, TEXT, url, 0f, 0f)
                            } else {
                                activity?.call("open_url", url)
                            }
                        }

                        override fun updateDrawState(paint: TextPaint) {
                            if (color != null) {
                                paint.color = color
                            }
                            paint.isUnderlineText = false
                        }
                    },
                    start,
                    end,
                    flags
                )
                if (color != null) {
                    spannable.setSpan(ForegroundColorSpan(color), start, end, flags)
                }
                clickable = true
            }
        }
        if (n.selectable) {
            view.setText(spannable, TextView.BufferType.SPANNABLE)
            view.movementMethod =
                if (clickable) {
                    SelectableLinkMovementMethod
                } else {
                    ArrowKeyMovementMethod.getInstance()
                }
        } else {
            view.text = spannable
            view.movementMethod = if (clickable) LinkMovementMethod.getInstance() else null
            if (clickable && (n.listen and L_ACTIVATE) == 0) {
                view.isClickable = false
                view.isLongClickable = false
            }
        }
    }

    private object SelectableLinkMovementMethod : ArrowKeyMovementMethod() {
        override fun onTouchEvent(
            widget: TextView,
            buffer: Spannable,
            event: MotionEvent,
        ): Boolean {
            if (event.action == MotionEvent.ACTION_UP &&
                !widget.hasSelection() &&
                event.eventTime - event.downTime < ViewConfiguration.getLongPressTimeout()
            ) {
                val layout = widget.layout
                if (layout != null) {
                    val x = (event.x - widget.totalPaddingLeft + widget.scrollX).toInt()
                    val y = (event.y - widget.totalPaddingTop + widget.scrollY).toInt()
                    if (y in 0 until layout.height) {
                        val line = layout.getLineForVertical(y)
                        if (x >= layout.getLineLeft(line) && x <= layout.getLineRight(line)) {
                            val offset = layout.getOffsetForHorizontal(line, x.toFloat())
                            val links = buffer.getSpans(offset, offset, ClickableSpan::class.java)
                            if (links.isNotEmpty()) {
                                links[0].onClick(widget)
                                return true
                            }
                        }
                    }
                }
            }
            return super.onTouchEvent(widget, buffer, event)
        }
    }

    private fun chipColors(parts: List<String>): Pair<Int, Int>? {
        if (parts.size < 5) {
            return null
        }
        val ink = parts[3].toLongOrNull() ?: return null
        val wash = parts[4].toLongOrNull() ?: return null
        return Pair(ink.toInt(), wash.toInt())
    }

    private fun chips(edit: EditText, n: N) {
        val text = edit.text ?: return
        for (old in text.getSpans(0, text.length, ChipInk::class.java)) {
            text.removeSpan(old)
        }
        for (old in text.getSpans(0, text.length, ChipBold::class.java)) {
            text.removeSpan(old)
        }
        val runs = n.runs
        if (runs.isNullOrEmpty()) {
            return
        }
        val len = text.length
        for (run in runs.split(";")) {
            val parts = run.split(",")
            if (parts.size < 3 || ((parts[2].toIntOrNull() ?: 0) and CHIP) == 0) {
                continue
            }
            val colors = chipColors(parts) ?: continue
            val start = Math.max(0, Math.min(len, parts[0].toIntOrNull() ?: continue))
            val end = Math.max(start, Math.min(len, parts[1].toIntOrNull() ?: continue))
            if (start == end) {
                continue
            }
            val flags = Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
            text.setSpan(ChipInk(colors.first), start, end, flags)
            text.setSpan(ChipBold(), start, end, flags)
        }
    }

    private class ChipInk(color: Int) : ForegroundColorSpan(color)

    private class ChipBold : StyleSpan(Typeface.BOLD)

    private fun input(cx: Context, n: N): EditText {
        val edit = Field(cx)
        edit.background = null
        edit.includeFontPadding = false
        edit.setPadding(0, 0, 0, 0)
        val id = n.id
        edit.addTextChangedListener(
            object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}

                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}

                override fun afterTextChanged(s: Editable?) {
                    if (n.applying || (n.listen and L_TEXT) == 0) {
                        return
                    }
                    n.value = s.toString()
                    send(id, TEXT, n.value, 0f, 0f)
                }
            }
        )
        edit.setOnFocusChangeListener { _, has ->
            n.focused = has
            if ((n.listen and L_FOCUS) != 0) {
                send(id, if (has) FOCUS else BLUR, null, 0f, 0f)
            }
        }
        edit.setOnEditorActionListener { _, action, event ->
            if ((n.listen and L_KEY) == 0) {
                return@setOnEditorActionListener false
            }
            // A hardware Enter produces both down and up. Leave modified keys
            // (including Shift+Enter) with EditText for native editing.
            if (event != null) {
                if (!event.hasNoModifiers()) return@setOnEditorActionListener false
                if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount != 0) {
                    return@setOnEditorActionListener true
                }
            } else if (action != (edit.imeOptions and EditorInfo.IME_MASK_ACTION)) {
                return@setOnEditorActionListener false
            }
            send(id, SUBMIT, null, 0f, 0f)
            true
        }
        return edit
    }

    /**
     * An [EditText] that can opt out of autofill. The composer is one of these: a chat prompt
     * must not bind the autofill service when it takes focus.
     */
    private class Field(context: Context) : EditText(context) {
        var prompt = false

        override fun getAutofillType(): Int {
            return if (prompt) AUTOFILL_TYPE_NONE else super.getAutofillType()
        }
    }

    private fun caret(edit: EditText, color: Int) {
        val cursor = GradientDrawable()
        cursor.setColor(color)
        cursor.setSize(px(2f), 0)
        edit.textCursorDrawable = cursor
        val handles =
            listOf(edit.textSelectHandle, edit.textSelectHandleLeft, edit.textSelectHandleRight)
        handles.forEach { it?.mutate()?.setTint(color) }
        edit.setTextSelectHandle(handles[0] ?: return)
        edit.setTextSelectHandleLeft(handles[1] ?: return)
        edit.setTextSelectHandleRight(handles[2] ?: return)
        edit.highlightColor = (color and 0x00FFFFFF) or 0x55000000
    }

    private fun inputState(edit: EditText, n: N) {
        var type =
            when (n.inputKind) {
                "password" -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                "number" -> InputType.TYPE_CLASS_NUMBER
                "uri" -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                "code" ->
                    InputType.TYPE_CLASS_TEXT or
                        InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
                        InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                else -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            }
        if (n.multiline) {
            type = type or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        }
        if (edit.inputType != type) {
            edit.inputType = type
        }
        val field = edit as Field
        if (n.multiline) {
            edit.minLines = 1
            edit.maxLines = if (n.maxLines > 0) n.maxLines else 6
            edit.ellipsize = if (n.maxLines == 1) TextUtils.TruncateAt.END else null
            edit.setHorizontallyScrolling(false)
            // A chat prompt. Credential fill stays off, and the keyboard does not take the screen.
            edit.imeOptions = edit.imeOptions or
                EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_FULLSCREEN
            edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            // Marking the field unimportant is not enough: an EditText still starts a fill
            // session. No autofill type keeps that session from starting on focus.
            field.prompt = true
        } else {
            edit.setSingleLine(true)
            val drop = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
            edit.imeOptions = edit.imeOptions and drop.inv()
            field.prompt = false
            if (edit.importantForAutofill == View.IMPORTANT_FOR_AUTOFILL_NO) {
                edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_AUTO
            }
        }
        relayoutNow(edit)
        val want = n.value ?: ""
        if (n.applying) {
            if (want != edit.text.toString()) {
                val was = n.applying
                n.applying = true
                edit.setText(want)
                edit.setSelection(want.length)
                n.applying = was
            }
        }
        n.applying = false
    }

    /**
     * A text view's `Layout` is built during measure, and changing its padding, ellipsis, line
     * count or size drops it until the next traversal. A touch that ends in between reads the
     * cursor from the view with no `Layout` and crashes (`Editor.onTouchUpEvent` sets the
     * selection to -1), so a view whose layout such a change dropped gets it back at its current
     * size at once.
     */
    internal fun relayoutNow(view: View) {
        val text = view as? TextView ?: return
        if (text.layout != null || text.width <= 0 || text.height <= 0) {
            return
        }
        text.measure(
            View.MeasureSpec.makeMeasureSpec(text.width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(text.height, View.MeasureSpec.EXACTLY),
        )
        text.layout(text.left, text.top, text.right, text.bottom)
    }

    private fun scroll(cx: Context, n: N, horizontal: Boolean): ScrollView {
        val inner = Flex(cx)
        n.inner = inner
        val fill =
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
            )
        if (horizontal) {
            inner.axis = Flex.HORIZONTAL
            val h = HorizontalScrollView(cx)
            h.isHorizontalScrollBarEnabled = false
            h.isFillViewport = true
            h.addView(
                inner,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
            )
            val holder = Holder(cx, h)
            n.scrollHost = h
            return holder
        }
        val view = HoldScrollView(cx)
        view.holdSet = { n.scrollHoldTarget >= 0 }
        view.holdResting = { n.scrollHoldTarget >= 0 && !n.scrollHoldBusy }
        n.scrollHost = view
        view.isFillViewport = true
        view.isVerticalScrollBarEnabled = false
        view.overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
        view.addView(inner, fill)
        // ScrollView may clamp scrollY while laying out the new viewport. Preserve the
        // previous anchor through that clamp, then report only the final position.
        view.setOnScrollChangeListener { _, _, _, _, _ ->
            if (!view.layingOut) scrolled(view, n)
        }
        view.afterResize = { contentChanged ->
            if (n.stick && n.atBottom) {
                view.scrollTo(0, (inner.height - view.height).coerceAtLeast(0))
            } else if (n.stick || (n.listen and L_SCROLL) != 0) {
                keepAnchor(view, n, contentChanged)
            } else {
                scrolled(view, n, contentChanged && (n.nearTop || n.nearBottom))
            }
        }
        return view
    }

    /**
     * A vertical scroll container that yields to the scroll hold the way Leyline's `leyline.m7`
     * ScrollView does (the `rh.n1` scroll-lock holder):
     *
     * - `m7.fling`: flings are ignored while a hold target is set (`n1.b()`).
     * - `m7.onOverScrolled`: overscroll is skipped while the hold is resting (`n1.a()`).
     * - `m7.scrollTo`: outside scroll requests are dropped while the hold is resting. The hold's own
     *   correction runs with the busy flag set, so `n1.a()` is false and it still reaches `super`.
     */
    private class HoldScrollView(cx: Context) : ScrollView(cx) {
        var holdSet: (() -> Boolean)? = null
        var holdResting: (() -> Boolean)? = null
        var afterResize: ((Boolean) -> Unit)? = null
        var layingOut = false
            private set
        private var lastHeight = 0

        override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
            val content = getChildAt(0)
            val before = content?.height
            val viewportChanged = lastHeight != height
            lastHeight = height
            layingOut = true
            try {
                super.onLayout(changed, l, t, r, b)
            } finally {
                layingOut = false
            }
            val contentChanged = before != content?.height
            if (viewportChanged || contentChanged) afterResize?.invoke(contentChanged)
        }

        override fun fling(velocityY: Int) {
            if (holdSet?.invoke() == true) {
                return
            }
            super.fling(velocityY)
        }

        override fun onOverScrolled(scrollX: Int, scrollY: Int, clampedX: Boolean, clampedY: Boolean) {
            if (holdResting?.invoke() == true) {
                return
            }
            super.onOverScrolled(scrollX, scrollY, clampedX, clampedY)
        }

        override fun scrollTo(x: Int, y: Int) {
            if (holdResting?.invoke() == true) {
                return
            }
            super.scrollTo(x, y)
        }
    }

    /** A sideways scroller, wrapped so it can be handled as the vertical one is. */
    private class Holder(cx: Context, inside: HorizontalScrollView) : ScrollView(cx) {
        init {
            isVerticalScrollBarEnabled = false
            isFillViewport = true
            addView(
                inside,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT
                )
            )
        }
    }

    private fun toBottom(view: View, n: N) {
        val inner = n.inner
        if (view !is ScrollView || inner == null) {
            return
        }
        val y = Math.max(0, inner.height - view.height)
        view.scrollTo(0, y)
        view.smoothScrollBy(0, 0)
    }

    private fun rows(n: N): ViewGroup {
        val inner = n.inner!!
        val first = inner.getChildAt(0)
        if (inner.childCount == 1 && first is ViewGroup) {
            return first
        }
        return inner
    }

    private fun markAnchor(view: ScrollView, n: N) {
        val rows = rows(n)
        val count = rows.childCount
        val y = view.scrollY
        n.anchor = null
        if (count == 0) {
            return
        }
        val base = rows.top
        var lo = 0
        var hi = count
        while (lo < hi) {
            val mid = (lo + hi) ushr 1
            if (base + rows.getChildAt(mid).bottom <= y) {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        if (lo < count) {
            val child = rows.getChildAt(lo)
            n.anchor = child
            n.anchorOffset = base + child.top - y
        }
    }

    private fun keepAnchor(view: ScrollView, n: N, contentChanged: Boolean) {
        if (n.inner == null) {
            return
        }
        val rows = rows(n)
        val anchor = n.anchor
        if (anchor != null && anchor.parent === rows) {
            val top = rows.top + anchor.top
            val before = view.scrollY
            view.scrollTo(0, Math.max(0, top - n.anchorOffset))
            val moved = view.scrollY - before
            if (moved != 0 && rows is Flex) {
                rows.rows?.shift(rows, moved)
            }
        }
        scrolled(view, n, contentChanged && (n.nearTop || n.nearBottom))
    }

    private fun scrolled(view: ScrollView, n: N) {
        scrolled(view, n, false)
    }

    private fun scrolled(view: ScrollView, n: N, again: Boolean) {
        val inner = n.inner ?: return
        markAnchor(view, n)
        val fromTop = view.scrollY
        val fromBottom = inner.height - (fromTop + view.height)
        val bottom = fromBottom <= px(AT_BOTTOM_DP.toFloat())
        val top = fromTop <= px(NEAR_TOP_DP.toFloat())
        val near = fromBottom <= px(NEAR_TOP_DP.toFloat())
        if (bottom != n.atBottom || top != n.nearTop || near != n.nearBottom || (again && (top || near))) {
            n.atBottom = bottom
            n.nearTop = top
            n.nearBottom = near
            if ((n.listen and L_SCROLL) != 0 && !n.adjustingScrollHold) {
                send(n.id, SCROLL, null, fromTop / density, Math.max(0, fromBottom) / density)
            }
        }
    }

    private fun picture(view: ImageView, n: N) {
        val src = n.src
        var bitmap: Bitmap? = null
        if (src != null && src.startsWith("icon:")) {
            bitmap = svg("icons/" + src.substring(5) + ".svg", n)
        } else if (src != null && src.startsWith("svg:")) {
            bitmap = svg(src.substring(4), n)
        } else if (src != null && src.startsWith("data:")) {
            bitmap = IMAGES[src.substring(5)]
        }
        view.scaleType = when (n.fit) {
            "cover" -> ImageView.ScaleType.CENTER_CROP
            "fill" -> ImageView.ScaleType.FIT_XY
            else -> ImageView.ScaleType.FIT_CENTER
        }
        view.setImageBitmap(bitmap)
        val tint = n.tint
        if (tint != null) {
            view.setColorFilter(tint, PorterDuff.Mode.SRC_IN)
        } else {
            view.clearColorFilter()
        }
    }

    private fun svg(path: String, n: N): Bitmap? {
        var side = Math.max(n.lp.width, n.lp.height)
        if (side <= 0) {
            side = px(20f)
        }
        val key = path + "@" + side
        val cached = ICONS[key]
        if (cached != null) {
            return cached
        }
        val pixels: IntArray?
        try {
            pixels = nativeSvg(path, side)
        } catch (notYet: UnsatisfiedLinkError) {
            return null
        }
        if (pixels == null || pixels.size != side * side) {
            return null
        }
        val bitmap = Bitmap.createBitmap(pixels, side, side, Bitmap.Config.ARGB_8888)
        ICONS[key] = bitmap
        return bitmap
    }

    /**
     * Shows the keyboard for a focused field through [InputMethodManager] so the input connection
     * is bound before the IME starts its animation. Calling `WindowInsetsController.show(ime)`
     * immediately after `requestFocus()` races `checkFocus()` and can bind a dummy connection
     * whose first frame has zero keyboard height.
     */
    private fun showKeyboard(view: View) {
        val imm = view.context.getSystemService(InputMethodManager::class.java)
        if (imm != null) {
            imm.showSoftInput(view, 0)
        } else {
            view.windowInsetsController?.show(WindowInsets.Type.ime())
        }
    }
}
