package dev.patchwork.ade.android;

import android.Manifest;
import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Insets;
import android.graphics.Matrix;
import android.graphics.Rect;
import android.graphics.RectF;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.util.DisplayMetrics;
import android.view.Display;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.ViewStructure;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowManager;
import android.view.autofill.AutofillManager;
import android.view.autofill.AutofillValue;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CursorAnchorInfo;
import android.view.inputmethod.EditorBoundsInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputContentInfo;
import android.view.inputmethod.InputMethodManager;
import android.webkit.MimeTypeMap;
import android.window.BackEvent;
import android.window.OnBackAnimationCallback;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/**
 * The app's activity: Android's NativeActivity, which runs the Rust app, plus a connection to the
 * software keyboard.
 *
 * <p>NativeActivity only hands the app key presses, so a keyboard bound to it cannot see the text
 * and offers no suggestions or spell checking. Here an invisible view takes the keyboard instead
 * and keeps a copy of the focused field's text, which the keyboard reads and edits as it would a
 * TextView's. Each edit goes to Rust whole, as the new text and selection; Rust sends its own
 * changes back. The Rust side is crates/loom/loom-android/src/android/keyboard.rs.
 *
 * <p>It also runs what only Java can: speech recognition, which fills the composer as the person
 * talks, the system file picker, whose files are sent with a message, and installing an update of
 * the app. Those report through nativeSpeech, nativeFile and nativeInstall, to
 * crates/loom/loom-android/src/android/device.rs.
 */
public final class PatchworkActivity extends NativeActivity {
    private static final long REFRESH_HOLD_MS = 300L;
    private static final long REFRESH_HOLD_MAX_MS = 2000L;
    private static final int BARS_MASK =
            WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
    private static final int BACK_STARTED = 0;
    private static final int BACK_PROGRESSED = 1;
    private static final int BACK_COMMITTED = 2;
    private static final int BACK_CANCELLED = 3;

    private Field field;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private final Runnable releaseRefreshRate = this::releaseRefreshRateWhenIdle;
    private float peakRefreshRate;
    private boolean refreshBoosted;
    private boolean drawing;
    private long refreshBoostStart;
    private long refreshLastInput;
    private Object backCallback;
    private boolean backCallbackRegistered;

    private static final int IME_MOVING = 0;
    private static final int IME_CUT = 1;
    private static final int IME_RESTS = 2;
    private static final float IME_MIN_TRAVEL_DP = 0.5f;

    private int imeAnimations;
    private int startImeBottom;
    private int endImeBottom;
    private boolean hasEndImeBottom;
    private int fullImeBottom;
    private int heldImeBottom = -1;
    private boolean imeSawFrame;
    private int settledImeBottom = -1;
    private float sentImeProgress = -1f;
    private int sentBarL = -1;
    private int sentBarT = -1;
    private int sentBarR = -1;
    private int sentBarB = -1;
    private int sentImeL = -1;
    private int sentImeT = -1;
    private int sentImeR = -1;
    private int sentImeB = -1;
    private boolean sentImeAnimating;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        configureWindow();
        peakRefreshRate = resolvePeakRefreshRate();
        field = new Field(this);
        addContentView(field, new ViewGroup.LayoutParams(1, 1));
        installInsetsCallbacks();
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        peakRefreshRate = resolvePeakRefreshRate();
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_MOVE:
            case MotionEvent.ACTION_POINTER_DOWN:
            case MotionEvent.ACTION_POINTER_UP:
                boostRefreshRate(true);
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                boostRefreshRate(false);
                break;
            default:
                break;
        }
        return super.dispatchTouchEvent(event);
    }

    public void setHighRefreshRate(boolean active) {
        runOnUiThread(() -> boostRefreshRate(active));
    }

    public void setDrawing(boolean active) {
        runOnUiThread(
                () -> {
                    drawing = active;
                    if (peakRefreshRate <= 0f) {
                        return;
                    }
                    mainHandler.removeCallbacks(releaseRefreshRate);
                    if (!active) {
                        mainHandler.postDelayed(releaseRefreshRate, REFRESH_HOLD_MS);
                    } else if (!refreshBoosted) {
                        refreshBoostStart = SystemClock.uptimeMillis();
                        setPreferredRefreshRate(peakRefreshRate);
                    }
                });
    }

    public void setBackEnabled(boolean enabled) {
        if (Build.VERSION.SDK_INT < 33) {
            return;
        }
        runOnUiThread(() -> updateBackCallback(enabled));
    }

    private void updateBackCallback(boolean enabled) {
        if (Build.VERSION.SDK_INT < 33 || enabled == backCallbackRegistered) {
            return;
        }
        if (enabled) {
            if (backCallback == null) {
                backCallback =
                        Build.VERSION.SDK_INT >= 34
                                ? BackApi34.create(this)
                                : BackApi33.create();
            }
            BackApi33.register(this, backCallback);
            backCallbackRegistered = true;
        } else if (backCallback != null) {
            BackApi33.unregister(this, backCallback);
            backCallbackRegistered = false;
        }
    }

    private static void reportBack(int phase, float progress, float touchX, float touchY) {
        try {
            nativeBack(phase, progress, touchX, touchY);
        } catch (UnsatisfiedLinkError notYet) {
            return;
        }
    }

    private static final class BackApi33 {
        private static Object create() {
            return (OnBackInvokedCallback)
                    () -> {
                        reportBack(BACK_STARTED, 0f, 0f, 0f);
                        reportBack(BACK_COMMITTED, 1f, 0f, 0f);
                    };
        }

        private static void register(PatchworkActivity activity, Object callback) {
            activity.getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(
                            OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                            (OnBackInvokedCallback) callback);
        }

        private static void unregister(PatchworkActivity activity, Object callback) {
            activity.getOnBackInvokedDispatcher()
                    .unregisterOnBackInvokedCallback((OnBackInvokedCallback) callback);
        }
    }

    private static final class BackApi34 {
        private static Object create(PatchworkActivity activity) {
            return new OnBackAnimationCallback() {
                @Override
                public void onBackStarted(BackEvent backEvent) {
                    activity.boostRefreshRate(true);
                    reportBack(
                            BACK_STARTED,
                            backEvent.getProgress(),
                            backEvent.getTouchX(),
                            backEvent.getTouchY());
                }

                @Override
                public void onBackProgressed(BackEvent backEvent) {
                    activity.boostRefreshRate(true);
                    reportBack(
                            BACK_PROGRESSED,
                            backEvent.getProgress(),
                            backEvent.getTouchX(),
                            backEvent.getTouchY());
                }

                @Override
                public void onBackInvoked() {
                    activity.boostRefreshRate(false);
                    reportBack(BACK_COMMITTED, 1f, 0f, 0f);
                }

                @Override
                public void onBackCancelled() {
                    activity.boostRefreshRate(false);
                    reportBack(BACK_CANCELLED, 0f, 0f, 0f);
                }
            };
        }
    }

    @SuppressWarnings("deprecation")
    private void configureWindow() {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        window.setDecorFitsSystemWindows(false);
        WindowManager.LayoutParams params = window.getAttributes();
        if (params.layoutInDisplayCutoutMode
                != WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS) {
            params.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
            window.setAttributes(params);
        }
        if (Build.VERSION.SDK_INT < 35) {
            window.setStatusBarColor(Color.TRANSPARENT);
            window.setNavigationBarColor(Color.TRANSPARENT);
        }
        window.setNavigationBarContrastEnforced(false);
    }

    private float resolvePeakRefreshRate() {
        Display display = getDisplay();
        if (display == null) {
            return 0f;
        }
        Display.Mode current = display.getMode();
        if (current == null) {
            return 0f;
        }
        int width = current.getPhysicalWidth();
        int height = current.getPhysicalHeight();
        float minRate = Float.MAX_VALUE;
        float maxRate = 0f;
        for (Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() == width && mode.getPhysicalHeight() == height) {
                float rate = mode.getRefreshRate();
                if (rate < minRate) {
                    minRate = rate;
                }
                if (rate > maxRate) {
                    maxRate = rate;
                }
            }
        }
        return maxRate - minRate >= 1.0f ? maxRate : 0f;
    }

    private void boostRefreshRate(boolean active) {
        if (peakRefreshRate <= 0f) {
            return;
        }
        mainHandler.removeCallbacks(releaseRefreshRate);
        long now = SystemClock.uptimeMillis();
        refreshLastInput = now;
        if (active) {
            if (!refreshBoosted) {
                refreshBoostStart = now;
                setPreferredRefreshRate(peakRefreshRate);
            }
        } else {
            mainHandler.postDelayed(releaseRefreshRate, REFRESH_HOLD_MS);
        }
    }

    private long refreshReleaseAt() {
        return Math.max(
                refreshLastInput + REFRESH_HOLD_MS,
                Math.min(refreshBoostStart + REFRESH_HOLD_MS, refreshLastInput + REFRESH_HOLD_MAX_MS));
    }

    private void releaseRefreshRateWhenIdle() {
        if (drawing) {
            return;
        }
        long wait = refreshReleaseAt() - SystemClock.uptimeMillis();
        if (wait > 0) {
            mainHandler.postDelayed(releaseRefreshRate, wait);
            return;
        }
        setPreferredRefreshRate(0f);
    }

    private void setPreferredRefreshRate(float rate) {
        refreshBoosted = rate > 0f;
        Window window = getWindow();
        if (window == null) {
            return;
        }
        WindowManager.LayoutParams params = window.getAttributes();
        if (params.preferredRefreshRate != rate) {
            params.preferredRefreshRate = rate;
            window.setAttributes(params);
        }
    }

    private void installInsetsCallbacks() {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        View target = findViewById(android.R.id.content);
        if (target == null) {
            target = window.getDecorView();
        }
        final View root = target;
        root.setOnApplyWindowInsetsListener(
                (view, insets) -> {
                    Insets bars = insets.getInsets(BARS_MASK);
                    if (imeAnimations == 0) {
                        Insets ime = insets.getInsets(WindowInsets.Type.ime());
                        reportInsets(bars, ime, ime.bottom > 0 ? 1f : 0f, false);
                        if (ime.bottom != settledImeBottom) {
                            reportImeSettled(ime.bottom);
                        }
                    } else if (sentImeL >= 0) {
                        reportInsets(
                                bars,
                                Insets.of(sentImeL, sentImeT, sentImeR, sentImeB),
                                sentImeProgress,
                                true);
                    }
                    return view.onApplyWindowInsets(insets);
                });
        root.setWindowInsetsAnimationCallback(
                new WindowInsetsAnimation.Callback(
                        WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    @Override
                    public void onPrepare(WindowInsetsAnimation animation) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) == 0) {
                            return;
                        }
                        imeAnimations++;
                        startImeBottom = Math.max(0, sentImeB);
                        hasEndImeBottom = false;
                        if (animation.getDurationMillis() < 0
                                && sentImeB > 0
                                && heldImeBottom < 0) {
                            heldImeBottom = sentImeB;
                        }
                        boostRefreshRate(true);
                    }

                    @Override
                    public WindowInsetsAnimation.Bounds onStart(
                            WindowInsetsAnimation animation,
                            WindowInsetsAnimation.Bounds bounds) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) == 0) {
                            return bounds;
                        }
                        imeSawFrame = false;
                        fullImeBottom = bounds.getUpperBound().bottom;
                        if (animation.getDurationMillis() < 0 || heldImeBottom >= 0) {
                            reportImeHiding(false);
                            return bounds;
                        }
                        WindowInsets current = root.getRootWindowInsets();
                        if (current == null) {
                            reportImeHiding(false);
                            return bounds;
                        }
                        int end = current.getInsets(WindowInsets.Type.ime()).bottom;
                        float minTravel =
                                IME_MIN_TRAVEL_DP * getResources().getDisplayMetrics().density;
                        if (Math.abs(end - startImeBottom) >= minTravel) {
                            endImeBottom = end;
                            hasEndImeBottom = true;
                            fullImeBottom = Math.max(end, startImeBottom);
                        }
                        reportImeHiding(hasEndImeBottom && endImeBottom == 0);
                        return bounds;
                    }

                    @Override
                    public WindowInsets onProgress(
                            WindowInsets insets, List<WindowInsetsAnimation> runningAnimations) {
                        WindowInsetsAnimation imeAnim = null;
                        for (int i = runningAnimations.size() - 1; i >= 0; i--) {
                            WindowInsetsAnimation anim = runningAnimations.get(i);
                            if ((anim.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                                imeAnim = anim;
                                break;
                            }
                        }
                        if (imeAnim == null || imeAnimations == 0) {
                            return insets;
                        }
                        float fraction = imeAnim.getInterpolatedFraction();
                        if (fraction < 1f) {
                            imeSawFrame = true;
                        }
                        Insets bars = insets.getInsets(BARS_MASK);
                        Insets rawIme = insets.getInsets(WindowInsets.Type.ime());
                        int bottom = rawIme.bottom;
                        if (heldImeBottom >= 0) {
                            bottom = heldImeBottom;
                        } else if (hasEndImeBottom) {
                            float clamped = Math.max(0f, Math.min(1f, fraction));
                            bottom =
                                    Math.round(
                                            startImeBottom
                                                    + (endImeBottom - startImeBottom) * clamped);
                        }
                        float progress =
                                fullImeBottom > 0
                                        ? Math.max(0f, Math.min(1f, bottom / (float) fullImeBottom))
                                        : 0f;
                        reportInsets(
                                bars,
                                Insets.of(rawIme.left, rawIme.top, rawIme.right, bottom),
                                progress,
                                true);
                        return insets;
                    }

                    @Override
                    public void onEnd(WindowInsetsAnimation animation) {
                        if ((animation.getTypeMask() & WindowInsets.Type.ime()) == 0) {
                            return;
                        }
                        if (imeAnimations > 0) {
                            imeAnimations--;
                        }
                        int end = imeEndState(imeAnimations, imeSawFrame);
                        if (end == IME_MOVING) {
                            return;
                        }
                        boolean released = heldImeBottom >= 0;
                        heldImeBottom = -1;
                        hasEndImeBottom = false;
                        WindowInsets current = root.getRootWindowInsets();
                        if (current != null) {
                            Insets ime = current.getInsets(WindowInsets.Type.ime());
                            reportInsets(
                                    current.getInsets(BARS_MASK),
                                    ime,
                                    ime.bottom > 0 ? 1f : 0f,
                                    false);
                            if (end == IME_RESTS && !released) {
                                reportImeSettled(ime.bottom);
                            }
                        }
                        boostRefreshRate(false);
                        root.requestApplyInsets();
                    }
                });
        root.requestApplyInsets();
    }

    private static int imeEndState(int running, boolean sawFrame) {
        if (running > 0) {
            return IME_MOVING;
        }
        return sawFrame ? IME_RESTS : IME_CUT;
    }

    private void reportInsets(Insets bars, Insets ime, float progress, boolean animating) {
        if (bars.left == sentBarL
                && bars.top == sentBarT
                && bars.right == sentBarR
                && bars.bottom == sentBarB
                && ime.left == sentImeL
                && ime.top == sentImeT
                && ime.right == sentImeR
                && ime.bottom == sentImeB
                && progress == sentImeProgress
                && animating == sentImeAnimating) {
            return;
        }
        try {
            nativeInsets(
                    bars.left,
                    bars.top,
                    bars.right,
                    bars.bottom,
                    ime.left,
                    ime.top,
                    ime.right,
                    ime.bottom,
                    progress,
                    animating);
            sentBarL = bars.left;
            sentBarT = bars.top;
            sentBarR = bars.right;
            sentBarB = bars.bottom;
            sentImeL = ime.left;
            sentImeT = ime.top;
            sentImeR = ime.right;
            sentImeB = ime.bottom;
            sentImeProgress = progress;
            sentImeAnimating = animating;
        } catch (UnsatisfiedLinkError notYet) {
            return;
        }
    }

    private void reportImeHiding(boolean hiding) {
        try {
            nativeImeHiding(hiding);
        } catch (UnsatisfiedLinkError notYet) {
            return;
        }
    }

    private void reportImeSettled(int bottom) {
        try {
            nativeImeSettled(bottom);
            settledImeBottom = bottom;
        } catch (UnsatisfiedLinkError notYet) {
            return;
        }
    }

    // Called by Rust on its own thread; each hands the work to the UI thread.

    /** Shows the keyboard for the field. */
    public void keyboardShow() {
        runOnUiThread(() -> field.show());
    }

    /** Hides the keyboard. */
    public void keyboardHide() {
        runOnUiThread(() -> field.hide());
    }

    /** Starts the keyboard over on a newly focused field, or on new settings for the field. */
    public void keyboardStart(
            String text, int selStart, int selEnd, int inputType, int imeOptions, int generation) {
        runOnUiThread(() -> field.start(text, selStart, selEnd, inputType, imeOptions, generation));
    }

    public void keyboardStartAndShow(
            String text, int selStart, int selEnd, int inputType, int imeOptions, int generation) {
        runOnUiThread(
                () -> field.startAndShow(text, selStart, selEnd, inputType, imeOptions, generation));
    }

    /** Tells the keyboard the app changed the field's text or selection. */
    public void keyboardUpdate(
            String text, int selStart, int selEnd, int generation, int seen, boolean replace) {
        runOnUiThread(() -> field.update(text, selStart, selEnd, generation, seen, replace));
    }

    public void keyboardBounds(int left, int top, int right, int bottom) {
        runOnUiThread(() -> field.setBounds(left, top, right, bottom));
    }

    public float[] gestureConfig() {
        ViewConfiguration vc = ViewConfiguration.get(this);
        DisplayMetrics metrics = getResources().getDisplayMetrics();
        return new float[] {
            vc.getScaledTouchSlop(),
            vc.getScaledDoubleTapSlop(),
            ViewConfiguration.getDoubleTapTimeout(),
            ViewConfiguration.getLongPressTimeout(),
            vc.getScaledMinimumFlingVelocity(),
            vc.getScaledMaximumFlingVelocity(),
            ViewConfiguration.getScrollFriction(),
            metrics.density * 160f
        };
    }

    public void setGestureExclusion(int left, int top, int right, int bottom) {
        runOnUiThread(
                () -> {
                    Window window = getWindow();
                    if (window == null) {
                        return;
                    }
                    View decor = window.getDecorView();
                    if (right <= left || bottom <= top) {
                        decor.setSystemGestureExclusionRects(Collections.emptyList());
                        return;
                    }
                    float density = getResources().getDisplayMetrics().density;
                    int maxHeight = Math.max(1, Math.round(200f * density));
                    int clampedTop = top;
                    int clampedBottom = bottom;
                    if (clampedBottom - clampedTop > maxHeight) {
                        int centerY = (clampedTop + clampedBottom) / 2;
                        clampedTop = centerY - maxHeight / 2;
                        clampedBottom = clampedTop + maxHeight;
                    }
                    decor.setSystemGestureExclusionRects(
                            Collections.singletonList(
                                    new Rect(left, clampedTop, right, clampedBottom)));
                });
    }

    /** Plays the haptic numbered `kind`, in the order of the app's haptic kinds. */
    public void haptic(int kind) {
        int constant = hapticConstant(kind);
        runOnUiThread(() -> field.performHapticFeedback(constant));
    }

    /** The haptic feedback constant for the app's haptic `kind`, or a near one on older phones. */
    private static int hapticConstant(int kind) {
        boolean modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE;
        switch (kind) {
            case 0:
            case 5:
            case 28:
                return HapticFeedbackConstants.CLOCK_TICK;
            case 1:
            case 29:
                return HapticFeedbackConstants.VIRTUAL_KEY;
            case 2:
            case 9:
            case 32:
                return HapticFeedbackConstants.LONG_PRESS;
            case 3:
            case 11:
                return HapticFeedbackConstants.KEYBOARD_TAP;
            case 4:
            case 10:
                return HapticFeedbackConstants.CONTEXT_CLICK;
            case 6:
            case 19:
            case 30:
                return HapticFeedbackConstants.CONFIRM;
            case 7:
            case 8:
            case 20:
                return HapticFeedbackConstants.REJECT;
            case 12:
                return HapticFeedbackConstants.KEYBOARD_PRESS;
            case 13:
                return HapticFeedbackConstants.KEYBOARD_RELEASE;
            case 14:
                return HapticFeedbackConstants.VIRTUAL_KEY;
            case 15:
                return HapticFeedbackConstants.VIRTUAL_KEY_RELEASE;
            case 16:
                return HapticFeedbackConstants.TEXT_HANDLE_MOVE;
            case 17:
                return modern
                        ? HapticFeedbackConstants.TOGGLE_ON
                        : HapticFeedbackConstants.VIRTUAL_KEY;
            case 18:
                return modern
                        ? HapticFeedbackConstants.TOGGLE_OFF
                        : HapticFeedbackConstants.VIRTUAL_KEY_RELEASE;
            case 21:
                return HapticFeedbackConstants.GESTURE_START;
            case 22:
                return HapticFeedbackConstants.GESTURE_END;
            case 23:
                return modern
                        ? HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
                        : HapticFeedbackConstants.CONTEXT_CLICK;
            case 24:
                return modern
                        ? HapticFeedbackConstants.GESTURE_THRESHOLD_DEACTIVATE
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 25:
                return modern
                        ? HapticFeedbackConstants.DRAG_START
                        : HapticFeedbackConstants.LONG_PRESS;
            case 26:
                return modern
                        ? HapticFeedbackConstants.SEGMENT_TICK
                        : HapticFeedbackConstants.CLOCK_TICK;
            case 27:
                return modern
                        ? HapticFeedbackConstants.SEGMENT_FREQUENT_TICK
                        : HapticFeedbackConstants.TEXT_HANDLE_MOVE;
            case 31:
                return HapticFeedbackConstants.CLOCK_TICK;
            default:
                return HapticFeedbackConstants.VIRTUAL_KEY;
        }
    }

    /** The system's animator duration scale and transition animation scale. */
    public float[] animationScales() {
        ContentResolver resolver = getContentResolver();
        return new float[] {
            Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f),
            Settings.Global.getFloat(resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, 1f)
        };
    }

    // Speech and files.

    /** The request code of the file picker. */
    private static final int PICK_FILES = 1;
    /** The request code of the microphone permission. */
    private static final int ASK_MICROPHONE = 2;
    /** The largest file the picker reads, as the Patchwork takes about 16 MB a message. */
    private static final int MOST_BYTES = 10 * 1024 * 1024;

    // What nativeSpeech's `kind` says.
    private static final int SPEECH_READY = 0;
    private static final int SPEECH_PARTIAL = 1;
    private static final int SPEECH_FINAL = 2;
    private static final int SPEECH_ERROR = 3;
    private static final int SPEECH_LEVEL = 4;
    /** The error sent when the phone has no speech recognizer. */
    private static final int NO_RECOGNIZER = -1;
    /** The error sent when the person refuses the microphone. */
    private static final int REFUSED = -2;

    private SpeechRecognizer recognizer;
    /** Whether to listen once the person allows the microphone. */
    private boolean listenWhenAllowed;

    /** Opens the system's file picker for any number of files of any kind. */
    public void pickFiles() {
        runOnUiThread(
                () -> {
                    Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                    intent.addCategory(Intent.CATEGORY_OPENABLE);
                    intent.setType("*/*");
                    intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                    startActivityForResult(intent, PICK_FILES);
                });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != PICK_FILES || result != RESULT_OK || data == null) {
            return;
        }
        ArrayList<Uri> picked = new ArrayList<>();
        if (data.getClipData() != null) {
            for (int i = 0; i < data.getClipData().getItemCount(); i++) {
                picked.add(data.getClipData().getItemAt(i).getUri());
            }
        } else if (data.getData() != null) {
            picked.add(data.getData());
        }
        ContentResolver resolver = getContentResolver();
        // Reading a large file takes a while, so it happens off the UI thread.
        new Thread(
                        () -> {
                            for (Uri uri : picked) {
                                String name = nameOf(resolver, uri);
                                byte[] bytes = read(resolver, uri);
                                try {
                                    nativeFile(name, bytes);
                                } catch (UnsatisfiedLinkError notYet) {
                                    return;
                                }
                            }
                        },
                        "Patchwork file reader")
                .start();
    }

    /** The name the picker shows for `uri`, or "file". */
    private static String nameOf(ContentResolver resolver, Uri uri) {
        try (Cursor cursor =
                resolver.query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst() && !cursor.isNull(0)) {
                return cursor.getString(0);
            }
        } catch (RuntimeException unreadable) {
            // Falls back to a plain name below.
        }
        return "file";
    }

    /** What `uri` holds, or null when it cannot be read or is over MOST_BYTES. */
    private static byte[] read(ContentResolver resolver, Uri uri) {
        try (InputStream in = resolver.openInputStream(uri)) {
            if (in == null) {
                return null;
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] chunk = new byte[64 * 1024];
            for (int n; (n = in.read(chunk)) != -1; ) {
                if (out.size() + n > MOST_BYTES) {
                    return null;
                }
                out.write(chunk, 0, n);
            }
            return out.toByteArray();
        } catch (Exception unreadable) {
            return null;
        }
    }

    // Updates.

    /** The action of the intent the installer answers with, through onNewIntent. */
    private static final String INSTALLED = "dev.patchwork.ade.android.INSTALLED";
    /** PendingIntent.FLAG_MUTABLE, from API 31: the installer adds its status to the intent. */
    private static final int MUTABLE = 0x02000000;

    // What nativeInstall's `kind` says.
    private static final int INSTALL_DOWNLOADING = 0;
    private static final int INSTALL_INSTALLING = 1;
    private static final int INSTALL_CANCELLED = 2;
    private static final int INSTALL_FAILED = 3;

    /**
     * Downloads the APK at `url` and hands it to Android's installer, which asks the person to
     * allow it and replaces this app with it. Android takes it only when the same key signed it.
     */
    public void installUpdate(String url) {
        new Thread(() -> download(url), "Patchwork updater").start();
    }

    /** installUpdate's work, off the UI thread. */
    private void download(String url) {
        PackageInstaller installer = getPackageManager().getPackageInstaller();
        PackageInstaller.Session session = null;
        HttpURLConnection connection = null;
        try {
            connection = (HttpURLConnection) new URL(url).openConnection();
            connection.setConnectTimeout(15_000);
            connection.setReadTimeout(30_000);
            int status = connection.getResponseCode();
            if (status != HttpURLConnection.HTTP_OK) {
                throw new IOException("The download failed (HTTP " + status + ").");
            }
            long length = connection.getContentLengthLong();

            PackageInstaller.SessionParams params =
                    new PackageInstaller.SessionParams(
                            PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(getPackageName());
            if (length > 0) {
                params.setSize(length);
            }
            int id = installer.createSession(params);
            session = installer.openSession(id);

            try (InputStream in = connection.getInputStream();
                    OutputStream out = session.openWrite("patchwork.apk", 0, length)) {
                byte[] chunk = new byte[64 * 1024];
                long done = 0;
                int shown = -1;
                for (int n; (n = in.read(chunk)) != -1; ) {
                    out.write(chunk, 0, n);
                    done += n;
                    // One report a percent, not one a chunk.
                    int percent = length > 0 ? (int) (done * 100 / length) : -1;
                    if (percent != shown) {
                        shown = percent;
                        reportInstall(INSTALL_DOWNLOADING, null, length > 0 ? percent / 100f : -1f);
                    }
                }
                session.fsync(out);
            }

            reportInstall(INSTALL_INSTALLING, null, 0);
            Intent answer = new Intent(this, PatchworkActivity.class).setAction(INSTALLED);
            PendingIntent pending =
                    PendingIntent.getActivity(
                            this, id, answer, PendingIntent.FLAG_UPDATE_CURRENT | MUTABLE);
            session.commit(pending.getIntentSender());
            session.close();
            session = null;
        } catch (Exception failure) {
            if (session != null) {
                session.abandon();
            }
            String why = failure.getMessage();
            reportInstall(
                    INSTALL_FAILED,
                    why != null && !why.isEmpty() ? why : "The update could not be downloaded.",
                    0);
        } finally {
            if (connection != null) {
                connection.disconnect();
            }
        }
    }

    /** The installer's answer: it needs the person to allow the install, or it is done. */
    @Override
    @SuppressWarnings("deprecation") // getParcelableExtra(String, Class) is API 33; min is 30.
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (!INSTALLED.equals(intent.getAction())) {
            return;
        }
        int status =
                intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        switch (status) {
            case PackageInstaller.STATUS_PENDING_USER_ACTION:
                Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
                if (confirm != null) {
                    startActivity(confirm);
                }
                break;
            case PackageInstaller.STATUS_SUCCESS:
                // Android replaces the app, which ends this process.
                break;
            case PackageInstaller.STATUS_FAILURE_ABORTED:
                reportInstall(INSTALL_CANCELLED, null, 0);
                break;
            default:
                String why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
                reportInstall(
                        INSTALL_FAILED,
                        why != null && !why.isEmpty() ? why : "Android did not install the update.",
                        0);
                break;
        }
    }

    /** Sends nativeInstall, unless Rust has not registered it yet. */
    private static void reportInstall(int kind, String text, float value) {
        try {
            nativeInstall(kind, text, value);
        } catch (UnsatisfiedLinkError notYet) {
            // Nothing is listening for it yet.
        }
    }

    /** Listens for one phrase, asking for the microphone first if the app may not use it yet. */
    public void speechStart() {
        runOnUiThread(
                () -> {
                    if (checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                            != PackageManager.PERMISSION_GRANTED) {
                        listenWhenAllowed = true;
                        requestPermissions(
                                new String[] {Manifest.permission.RECORD_AUDIO}, ASK_MICROPHONE);
                        return;
                    }
                    listen();
                });
    }

    /** Stops listening; the phrase so far arrives as the final one. */
    public void speechStop() {
        runOnUiThread(
                () -> {
                    listenWhenAllowed = false;
                    if (recognizer != null) {
                        recognizer.stopListening();
                    }
                });
    }

    /** Stops listening and drops what was heard. */
    public void speechCancel() {
        runOnUiThread(
                () -> {
                    listenWhenAllowed = false;
                    if (recognizer != null) {
                        recognizer.cancel();
                    }
                });
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(request, permissions, results);
        if (request != ASK_MICROPHONE) {
            return;
        }
        boolean allowed = results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
        if (!listenWhenAllowed) {
            return;
        }
        listenWhenAllowed = false;
        if (allowed) {
            listen();
        } else {
            speech(SPEECH_ERROR, null, REFUSED);
        }
    }

    private void listen() {
        if (!SpeechRecognizer.isRecognitionAvailable(this)) {
            speech(SPEECH_ERROR, null, NO_RECOGNIZER);
            return;
        }
        if (recognizer == null) {
            recognizer = SpeechRecognizer.createSpeechRecognizer(this);
            recognizer.setRecognitionListener(new Listener());
        }
        Intent intent = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH);
        intent.putExtra(
                RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM);
        intent.putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true);
        recognizer.startListening(intent);
    }

    @Override
    protected void onDestroy() {
        mainHandler.removeCallbacks(releaseRefreshRate);
        updateBackCallback(false);
        if (recognizer != null) {
            recognizer.destroy();
            recognizer = null;
        }
        super.onDestroy();
    }

    private static void speech(int kind, String text, float value) {
        try {
            nativeSpeech(kind, text, value);
        } catch (UnsatisfiedLinkError notYet) {
            // Rust registers the natives as it starts; nothing listens before then.
        }
    }

    /** The first of the phrases in `results`, or "". */
    private static String best(Bundle results) {
        ArrayList<String> heard =
                results == null
                        ? null
                        : results.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
        return heard == null || heard.isEmpty() ? "" : heard.get(0);
    }

    /** Hands what the recognizer hears to Rust. */
    private final class Listener implements RecognitionListener {
        @Override
        public void onReadyForSpeech(Bundle params) {
            speech(SPEECH_READY, null, 0);
        }

        @Override
        public void onBeginningOfSpeech() {}

        @Override
        public void onRmsChanged(float rmsdB) {
            speech(SPEECH_LEVEL, null, rmsdB);
        }

        @Override
        public void onBufferReceived(byte[] buffer) {}

        @Override
        public void onEndOfSpeech() {}

        @Override
        public void onError(int error) {
            speech(SPEECH_ERROR, null, error);
        }

        @Override
        public void onResults(Bundle results) {
            speech(SPEECH_FINAL, best(results), 0);
        }

        @Override
        public void onPartialResults(Bundle results) {
            speech(SPEECH_PARTIAL, best(results), 0);
        }

        @Override
        public void onEvent(int type, Bundle params) {}
    }

    /** Speech recognition moved on: see the SPEECH_ kinds for what `text` and `value` hold. */
    static native void nativeSpeech(int kind, String text, float value);

    /** A picked file, its bytes null when it could not be read whole. */
    static native void nativeFile(String name, byte[] data);

    /** An update moved on: see the INSTALL_ kinds for what `text` and `value` hold. */
    static native void nativeInstall(int kind, String text, float value);

    /** The keyboard edited the field: its whole text and selection, after Rust's `generation`. */
    static native void nativeEdit(
            String text, int selStart, int selEnd, int generation, int number);

    /** The keyboard's action key (Send, Done, Search...) was pressed. */
    static native void nativeAction();

    static native void nativeInsets(
            int barLeft,
            int barTop,
            int barRight,
            int barBottom,
            int imeLeft,
            int imeTop,
            int imeRight,
            int imeBottom,
            float imeProgress,
            boolean imeAnimating);

    static native void nativeImeSettled(int imeBottom);

    static native void nativeImeHiding(boolean hiding);

    static native void nativeBack(int phase, float progress, float touchX, float touchY);

    private static final class BoundsApi33 {
        private static void apply(CursorAnchorInfo.Builder builder, Rect bounds) {
            RectF rect = new RectF(bounds);
            builder.setEditorBoundsInfo(
                    new EditorBoundsInfo.Builder()
                            .setEditorBounds(rect)
                            .setHandwritingBounds(rect)
                            .build());
        }
    }

    /** The invisible view the keyboard binds to, holding the focused field's text. */
    private static final class Field extends View {
        private static final String[] CONTENT_MIME_TYPES = {
            "image/*", "image/png", "image/jpeg", "image/webp", "image/gif"
        };

        private final InputMethodManager keyboard;
        private final AutofillManager autofill;
        private final Editable text = Editable.Factory.getInstance().newEditable("");
        private final Rect cursorBounds = new Rect();
        private final int[] windowOffset = new int[2];
        private int inputType = InputType.TYPE_CLASS_TEXT;
        private int imeOptions = EditorInfo.IME_ACTION_DONE;
        /** The last state Rust sent; edits name it so Rust can drop those made before it. */
        private int generation;
        /** How many edits went to Rust; its updates say how many it took. */
        private int edits;
        private boolean hasCursorBounds;
        private boolean monitorCursor;

        Field(Context context) {
            super(context);
            keyboard = context.getSystemService(InputMethodManager.class);
            autofill = context.getSystemService(AutofillManager.class);
            setFocusable(true);
            setFocusableInTouchMode(true);
            setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public int getAutofillType() {
            return View.AUTOFILL_TYPE_TEXT;
        }

        @Override
        public AutofillValue getAutofillValue() {
            return AutofillValue.forText(text.toString());
        }

        @Override
        public void autofill(AutofillValue value) {
            if (value == null || !value.isText()) {
                return;
            }
            CharSequence inserted = value.getTextValue();
            String next = inserted != null ? inserted.toString() : "";
            text.replace(0, text.length(), next);
            BaseInputConnection.removeComposingSpans(text);
            Selection.setSelection(text, text.length());
            edited();
        }

        @Override
        public void onProvideAutofillStructure(ViewStructure structure, int flags) {
            super.onProvideAutofillStructure(structure, flags);
            structure.setAutofillType(View.AUTOFILL_TYPE_TEXT);
            structure.setAutofillValue(getAutofillValue());
            structure.setInputType(inputType);
            if (hasCursorBounds) {
                structure.setDimens(
                        cursorBounds.left,
                        cursorBounds.top,
                        0,
                        0,
                        Math.max(1, cursorBounds.width()),
                        Math.max(1, cursorBounds.height()));
            }
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = inputType;
            info.imeOptions =
                    imeOptions | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            info.initialSelStart = Selection.getSelectionStart(text);
            info.initialSelEnd = Selection.getSelectionEnd(text);
            info.setInitialSurroundingText(text);
            info.contentMimeTypes = CONTENT_MIME_TYPES;
            Connection connection = new Connection(this);
            info.initialCapsMode = connection.getCursorCapsMode(inputType);
            return connection;
        }

        void show() {
            requestFocus();
            keyboard.showSoftInput(this, 0);
        }

        void hide() {
            monitorCursor = false;
            keyboard.hideSoftInputFromWindow(getWindowToken(), 0);
        }

        void start(String value, int selStart, int selEnd, int type, int options, int generation) {
            this.generation = generation;
            inputType = type;
            imeOptions = options;
            set(value, selStart, selEnd);
            keyboard.restartInput(this);
            if (monitorCursor) {
                pushCursorAnchor();
            }
        }

        void startAndShow(
                String value, int selStart, int selEnd, int type, int options, int generation) {
            this.generation = generation;
            inputType = type;
            imeOptions = options;
            set(value, selStart, selEnd);
            requestFocus();
            keyboard.restartInput(this);
            keyboard.showSoftInput(this, 0);
            if (monitorCursor) {
                pushCursorAnchor();
            }
        }

        void update(
                String value, int selStart, int selEnd, int generation, int seen, boolean replace) {
            this.generation = generation;
            if (!replace && seen != edits) {
                return;
            }
            if (text.toString().equals(value)) {
                Selection.setSelection(text, clamp(selStart), clamp(selEnd));
                tell();
            } else {
                // The keyboard caches the text around the cursor, so new text starts it over.
                set(value, selStart, selEnd);
                keyboard.restartInput(this);
            }
            if (monitorCursor) {
                pushCursorAnchor();
            }
        }

        void setBounds(int left, int top, int right, int bottom) {
            if (right <= left || bottom <= top) {
                hasCursorBounds = false;
                return;
            }
            cursorBounds.set(left, top, right, bottom);
            hasCursorBounds = true;
            if (monitorCursor) {
                pushCursorAnchor();
            }
        }

        void requestCursorUpdates(boolean immediate, boolean monitor) {
            monitorCursor = monitor;
            if (immediate || monitor) {
                pushCursorAnchor();
            }
        }

        void pushCursorAnchor() {
            if (!hasCursorBounds || keyboard == null) {
                return;
            }
            CursorAnchorInfo.Builder builder = new CursorAnchorInfo.Builder();
            int selStart = Selection.getSelectionStart(text);
            int selEnd = Selection.getSelectionEnd(text);
            builder.setSelectionRange(selStart, selEnd);
            int compStart = BaseInputConnection.getComposingSpanStart(text);
            int compEnd = BaseInputConnection.getComposingSpanEnd(text);
            if (compStart >= 0 && compEnd > compStart) {
                builder.setComposingText(compStart, text.subSequence(compStart, compEnd));
            }
            getLocationOnScreen(windowOffset);
            Matrix matrix = new Matrix();
            matrix.setTranslate(windowOffset[0], windowOffset[1]);
            builder.setMatrix(matrix);
            builder.setInsertionMarkerLocation(
                    cursorBounds.left,
                    cursorBounds.top,
                    cursorBounds.bottom,
                    cursorBounds.bottom,
                    CursorAnchorInfo.FLAG_HAS_VISIBLE_REGION);
            if (Build.VERSION.SDK_INT >= 33) {
                BoundsApi33.apply(builder, cursorBounds);
            }
            keyboard.updateCursorAnchorInfo(this, builder.build());
        }

        private void set(String value, int selStart, int selEnd) {
            text.replace(0, text.length(), value);
            BaseInputConnection.removeComposingSpans(text);
            Selection.setSelection(text, clamp(selStart), clamp(selEnd));
        }

        private int clamp(int offset) {
            return Math.max(0, Math.min(offset, text.length()));
        }

        /** Tells the keyboard where the selection and the word being composed are. */
        private void tell() {
            keyboard.updateSelection(
                    this,
                    Selection.getSelectionStart(text),
                    Selection.getSelectionEnd(text),
                    BaseInputConnection.getComposingSpanStart(text),
                    BaseInputConnection.getComposingSpanEnd(text));
            if (monitorCursor) {
                pushCursorAnchor();
            }
        }

        /** Tells the keyboard and Rust what an edit left. */
        void edited() {
            tell();
            if (autofill != null) {
                autofill.notifyValueChanged(this);
            }
            try {
                nativeEdit(
                        text.toString(),
                        Selection.getSelectionStart(text),
                        Selection.getSelectionEnd(text),
                        generation,
                        edits + 1);
                edits++;
            } catch (UnsatisfiedLinkError notYet) {
                // Rust registers the natives as it starts; an edit before then has no field.
            }
        }

        void action() {
            try {
                nativeAction();
            } catch (UnsatisfiedLinkError notYet) {
                // As in edited().
            }
        }
    }

    /**
     * The keyboard's connection to the field. Edits reach Rust once each, at the end of the batch
     * they are in.
     */
    private static final class Connection extends BaseInputConnection {
        private final Field field;
        private int batch;
        /** Whether the text or selection changed since Rust last heard. */
        private boolean dirty;

        Connection(Field field) {
            super(field, true);
            this.field = field;
        }

        @Override
        public Editable getEditable() {
            return field.text;
        }

        /** Tells Rust of the changes so far unless a batch is still open. */
        private boolean report(boolean result) {
            if (batch == 0 && dirty) {
                dirty = false;
                field.edited();
            }
            return result;
        }

        @Override
        public boolean beginBatchEdit() {
            batch++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (batch > 0) {
                batch--;
            }
            report(true);
            return batch > 0;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            dirty = true;
            return report(super.commitText(text, newCursorPosition));
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            dirty = true;
            return report(super.setComposingText(text, newCursorPosition));
        }

        @Override
        public boolean setComposingRegion(int start, int end) {
            dirty = true;
            return report(super.setComposingRegion(start, end));
        }

        @Override
        public boolean finishComposingText() {
            dirty = true;
            return report(super.finishComposingText());
        }

        @Override
        public boolean deleteSurroundingText(int beforeLength, int afterLength) {
            dirty = true;
            return report(super.deleteSurroundingText(beforeLength, afterLength));
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength) {
            dirty = true;
            return report(super.deleteSurroundingTextInCodePoints(beforeLength, afterLength));
        }

        @Override
        public boolean setSelection(int start, int end) {
            dirty = true;
            return report(super.setSelection(start, end));
        }

        @Override
        public boolean performContextMenuAction(int id) {
            dirty = true;
            return report(super.performContextMenuAction(id));
        }

        /**
         * Types and deletes here what the keyboard's keys would, as a TextView does, so the
         * keyboard keeps its place. Other keys, such as Enter, go on to the app.
         */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            int code = event.getKeyCode();
            if (code != KeyEvent.KEYCODE_DEL && code != KeyEvent.KEYCODE_FORWARD_DEL) {
                int typed = event.getUnicodeChar();
                boolean shortcut =
                        (event.getMetaState()
                                        & (KeyEvent.META_CTRL_MASK
                                                | KeyEvent.META_ALT_MASK
                                                | KeyEvent.META_META_MASK))
                                != 0;
                if (typed == 0 || Character.isISOControl(typed) || shortcut) {
                    return super.sendKeyEvent(event);
                }
                if (event.getAction() == KeyEvent.ACTION_DOWN) {
                    commitText(new String(Character.toChars(typed)), 1);
                }
                return true;
            }
            if (event.getAction() != KeyEvent.ACTION_DOWN) {
                return true;
            }
            Editable text = getEditable();
            int start = Selection.getSelectionStart(text);
            int end = Selection.getSelectionEnd(text);
            beginBatchEdit();
            finishComposingText();
            if (start != end) {
                text.delete(Math.min(start, end), Math.max(start, end));
                dirty = true;
            } else if (code == KeyEvent.KEYCODE_DEL) {
                deleteSurroundingTextInCodePoints(1, 0);
            } else {
                deleteSurroundingTextInCodePoints(0, 1);
            }
            endBatchEdit();
            return true;
        }

        @Override
        public boolean performEditorAction(int actionCode) {
            field.action();
            return true;
        }

        @Override
        public boolean requestCursorUpdates(int cursorUpdateMode) {
            boolean immediate = (cursorUpdateMode & InputConnection.CURSOR_UPDATE_IMMEDIATE) != 0;
            boolean monitor = (cursorUpdateMode & InputConnection.CURSOR_UPDATE_MONITOR) != 0;
            field.requestCursorUpdates(immediate, monitor);
            return true;
        }

        @Override
        public boolean commitContent(InputContentInfo inputContentInfo, int flags, Bundle opts) {
            if (inputContentInfo == null) {
                return false;
            }
            boolean grant = (flags & InputConnection.INPUT_CONTENT_GRANT_READ_URI_PERMISSION) != 0;
            if (grant) {
                try {
                    inputContentInfo.requestPermission();
                } catch (RuntimeException denied) {
                    return false;
                }
            }
            Uri uri = inputContentInfo.getContentUri();
            ContentResolver resolver = field.getContext().getContentResolver();
            String mime =
                    inputContentInfo.getDescription().getMimeTypeCount() > 0
                            ? inputContentInfo.getDescription().getMimeType(0)
                            : resolver.getType(uri);
            new Thread(
                            () -> {
                                try {
                                    String name = nameOf(resolver, uri);
                                    if ("file".equals(name) && mime != null) {
                                        String ext =
                                                MimeTypeMap.getSingleton()
                                                        .getExtensionFromMimeType(mime);
                                        if (ext != null && !ext.isEmpty()) {
                                            name = "pasted." + ext;
                                        }
                                    }
                                    byte[] bytes = read(resolver, uri);
                                    nativeFile(name, bytes);
                                } catch (UnsatisfiedLinkError notYet) {
                                    // Ignored before native registration.
                                } finally {
                                    if (grant) {
                                        inputContentInfo.releasePermission();
                                    }
                                }
                            },
                            "Patchwork IME content")
                    .start();
            return true;
        }
    }
}
