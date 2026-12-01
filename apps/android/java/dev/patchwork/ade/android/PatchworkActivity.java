package dev.patchwork.ade.android;

import android.Manifest;
import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.view.HapticFeedbackConstants;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;

/**
 * The app's activity: Android's NativeActivity, which runs the Rust app, plus a connection to the
 * software keyboard.
 *
 * <p>NativeActivity only hands the app key presses, so a keyboard bound to it cannot see the text
 * and offers no suggestions or spell checking. Here an invisible view takes the keyboard instead
 * and keeps a copy of the focused field's text, which the keyboard reads and edits as it would a
 * TextView's. Each edit goes to Rust whole, as the new text and selection; Rust sends its own
 * changes back. The Rust side is crates/patchwork_android_platform/src/android/keyboard.rs.
 *
 * <p>It also runs what only Java can: speech recognition, which fills the composer as the person
 * talks, the system file picker, whose files are sent with a message, and installing an update of
 * the app. Those report through nativeSpeech, nativeFile and nativeInstall, to
 * crates/patchwork_android_platform/src/android/device.rs.
 */
public final class PatchworkActivity extends NativeActivity {
    private Field field;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        field = new Field(this);
        addContentView(field, new ViewGroup.LayoutParams(1, 1));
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

    /** Tells the keyboard the app changed the field's text or selection. */
    public void keyboardUpdate(String text, int selStart, int selEnd, int generation) {
        runOnUiThread(() -> field.update(text, selStart, selEnd, generation));
    }

    /** Taps the vibration motor once, the click a pressed button gives. */
    public void haptic() {
        runOnUiThread(() -> field.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY));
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
    static native void nativeEdit(String text, int selStart, int selEnd, int generation);

    /** The keyboard's action key (Send, Done, Search...) was pressed. */
    static native void nativeAction();

    /** The invisible view the keyboard binds to, holding the focused field's text. */
    private static final class Field extends View {
        private final InputMethodManager keyboard;
        private final Editable text = Editable.Factory.getInstance().newEditable("");
        private int inputType = InputType.TYPE_CLASS_TEXT;
        private int imeOptions = EditorInfo.IME_ACTION_DONE;
        /** The last state Rust sent; edits name it so Rust can drop those made before it. */
        private int generation;

        Field(Context context) {
            super(context);
            keyboard = context.getSystemService(InputMethodManager.class);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo info) {
            info.inputType = inputType;
            info.imeOptions =
                    imeOptions | EditorInfo.IME_FLAG_NO_FULLSCREEN | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            info.initialSelStart = Selection.getSelectionStart(text);
            info.initialSelEnd = Selection.getSelectionEnd(text);
            info.setInitialSurroundingText(text);
            Connection connection = new Connection(this);
            info.initialCapsMode = connection.getCursorCapsMode(inputType);
            return connection;
        }

        void show() {
            requestFocus();
            keyboard.showSoftInput(this, 0);
        }

        void hide() {
            keyboard.hideSoftInputFromWindow(getWindowToken(), 0);
        }

        void start(String value, int selStart, int selEnd, int type, int options, int generation) {
            this.generation = generation;
            inputType = type;
            imeOptions = options;
            set(value, selStart, selEnd);
            keyboard.restartInput(this);
        }

        void update(String value, int selStart, int selEnd, int generation) {
            this.generation = generation;
            if (text.toString().equals(value)) {
                Selection.setSelection(text, clamp(selStart), clamp(selEnd));
                tell();
            } else {
                // The keyboard caches the text around the cursor, so new text starts it over.
                set(value, selStart, selEnd);
                keyboard.restartInput(this);
            }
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
        }

        /** Tells the keyboard and Rust what an edit left. */
        void edited() {
            tell();
            try {
                nativeEdit(
                        text.toString(),
                        Selection.getSelectionStart(text),
                        Selection.getSelectionEnd(text),
                        generation);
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
         * Deletes here what the keyboard's delete keys would, as a TextView does, so the keyboard
         * keeps its place. Other keys, such as Enter, go on to the app.
         */
        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            int code = event.getKeyCode();
            if (code != KeyEvent.KEYCODE_DEL && code != KeyEvent.KEYCODE_FORWARD_DEL) {
                return super.sendKeyEvent(event);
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
    }
}
