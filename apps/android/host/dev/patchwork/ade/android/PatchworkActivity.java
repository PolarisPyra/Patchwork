package dev.patchwork.ade.android;

import android.Manifest;
import android.app.Activity;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import android.util.Log;
import android.view.HapticFeedbackConstants;
import android.view.View;
import android.view.Window;
import android.view.WindowInsetsController;
import android.view.inputmethod.InputMethodManager;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;

/**
 * The app's activity. The Rust guest builds the screen out of Android views through Loom; this
 * holds them, passes back presses and the app's comings and goings to it, and runs what only Java
 * can: haptics, links, the clipboard, speech recognition, the file picker, the camera permission
 * and installing an update of the app.
 */
public final class PatchworkActivity extends Activity {
    private static final int ASK_CAMERA = 3;

    private OnBackInvokedCallback backCallback;
    private Scanner waitingScanner;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().setDecorFitsSystemWindows(false);
        setContentView(Loom.attach(this));
        Loom.nativeStart(this, getFilesDir().getAbsolutePath(), dark(getResources().getConfiguration()));
    }

    private static boolean dark(Configuration config) {
        return (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @Override
    public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        Loom.send(0, Loom.APPEARANCE, null, dark(config) ? 1 : 0, 0);
    }

    @Override
    protected void onResume() {
        super.onResume();
        Loom.send(0, Loom.RESUME, null, 0, 0);
    }

    @Override
    protected void onPause() {
        super.onPause();
        Loom.send(0, Loom.PAUSE, null, 0, 0);
    }

    /** Runs what the guest asked for, on the UI thread. */
    void call(String method, String arg) {
        switch (method) {
            case "haptic":
                haptic(parse(arg));
                break;
            case "open_url":
                try {
                    startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(arg)));
                } catch (RuntimeException failed) {
                    Log.w("Patchwork", "the link did not open", failed);
                }
                break;
            case "copy":
                ClipboardManager clipboard =
                        (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
                if (clipboard != null) {
                    clipboard.setPrimaryClip(ClipData.newPlainText("Patchwork", arg));
                }
                break;
            case "speech_start":
                speechStart();
                break;
            case "speech_stop":
                speechStop();
                break;
            case "speech_cancel":
                speechCancel();
                break;
            case "pick_files":
                pickFiles();
                break;
            case "install_update":
                installUpdate(arg);
                break;
            case "keyboard_hide":
                View focus = getCurrentFocus();
                InputMethodManager imm =
                        (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (focus != null && imm != null) {
                    imm.hideSoftInputFromWindow(focus.getWindowToken(), 0);
                    focus.clearFocus();
                }
                break;
            case "back_enabled":
                setBackEnabled("1".equals(arg));
                break;
            case "bars":
                bars(arg);
                break;
            case "camera_settings":
                startActivity(
                        new Intent(
                                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.fromParts("package", getPackageName(), null)));
                break;
            default:
                Log.w("Patchwork", "unknown call " + method);
                break;
        }
    }

    private static int parse(String arg) {
        try {
            return Integer.parseInt(arg);
        } catch (NumberFormatException bad) {
            return 0;
        }
    }

    /** Colors the status and navigation bars: "color,dark" with the color as ARGB. */
    private void bars(String arg) {
        String[] parts = arg.split(",");
        if (parts.length < 2) {
            return;
        }
        int color;
        try {
            color = (int) Long.parseLong(parts[0]);
        } catch (NumberFormatException bad) {
            return;
        }
        boolean darkBars = "1".equals(parts[1]);
        Window window = getWindow();
        window.setStatusBarColor(color);
        window.setNavigationBarColor(color);
        window.getDecorView().setBackgroundColor(color);
        WindowInsetsController controller = window.getInsetsController();
        if (controller != null) {
            int light =
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            controller.setSystemBarsAppearance(darkBars ? 0 : light, light);
        }
    }

    /** Sends the back gesture to the guest while it has somewhere to go back to. */
    void setBackEnabled(boolean enabled) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            backWanted = enabled;
            return;
        }
        OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
        if (enabled && backCallback == null) {
            backCallback = () -> Loom.send(0, Loom.BACK, null, 0, 0);
            dispatcher.registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, backCallback);
        } else if (!enabled && backCallback != null) {
            dispatcher.unregisterOnBackInvokedCallback(backCallback);
            backCallback = null;
        }
    }

    private boolean backWanted;

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (backWanted) {
            Loom.send(0, Loom.BACK, null, 0, 0);
            return;
        }
        super.onBackPressed();
    }

    /** Asks for the camera for the scanner, which starts once it is allowed. */
    void askCamera(Scanner scanner) {
        waitingScanner = scanner;
        requestPermissions(new String[] {Manifest.permission.CAMERA}, ASK_CAMERA);
    }

    /** Plays the haptic numbered `kind`, in the order of the app's haptic kinds. */
    public void haptic(int kind) {
        int constant = hapticConstant(kind);
        runOnUiThread(() -> getWindow().getDecorView().performHapticFeedback(constant));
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
        if (request == ASK_CAMERA) {
            Scanner scanner = waitingScanner;
            waitingScanner = null;
            boolean granted =
                    results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED;
            if (scanner != null && granted) {
                scanner.start();
            } else if (scanner != null) {
                scanner.refuse();
            }
            return;
        }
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
        setBackEnabled(false);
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

    /** Speech recognition moved on: 0 ready, 1 partial words, 2 the final phrase, 3 an error, 4 a level. */
    static native void nativeSpeech(int kind, String text, float value);

    /** A picked file, its bytes null when it could not be read whole. */
    static native void nativeFile(String name, byte[] data);

    /** An update moved on: 0 downloading, 1 installing, 2 cancelled, 3 failed. */
    static native void nativeInstall(int kind, String text, float value);
}
