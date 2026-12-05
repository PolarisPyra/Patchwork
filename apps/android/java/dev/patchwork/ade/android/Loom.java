package dev.patchwork.ade.android;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.PorterDuff;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Handler;
import android.os.Looper;
import android.text.Editable;
import android.text.InputType;
import android.text.SpannableString;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.text.method.LinkMovementMethod;
import android.text.style.BackgroundColorSpan;
import android.text.style.ClickableSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.StyleSpan;
import android.text.style.TypefaceSpan;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.ScrollView;
import android.widget.TextView;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;

/**
 * Builds the app's screen out of Android views. The Rust guest describes the screen as a tree of
 * Loom elements and sends each change as a frame of operations; this inserts, moves, updates and
 * removes the views those operations name, and sends what the person does back as events.
 */
final class Loom {
    static final int ACTIVATE = 0;
    static final int TEXT = 1;
    static final int FOCUS = 2;
    static final int BLUR = 3;
    static final int SUBMIT = 4;
    static final int LONG = 5;
    static final int SCROLL = 6;
    static final int BACK = 7;
    static final int RESUME = 8;
    static final int PAUSE = 9;
    static final int APPEARANCE = 10;
    static final int DRAWER = 11;
    static final int DISMISS = 12;
    private static final long MORPH_MS = 330;

    private static final int L_ACTIVATE = 1;
    private static final int L_TEXT = 2;
    private static final int L_FOCUS = 4;
    private static final int L_KEY = 8;
    private static final int L_SCROLL = 16;

    private static final int K_TEXT = 3;
    private static final int K_IMAGE = 4;
    private static final int K_INPUT = 5;
    private static final int K_CANVAS = 6;
    private static final int K_SCROLL = 7;
    private static final int K_OVERLAY = 10;
    private static final int K_MEDIA = 11;

    private static final int NEAR_TOP_DP = 240;
    private static final int AT_BOTTOM_DP = 48;

    private static final String TAG = "Patchwork";
    private static final Handler UI = new Handler(Looper.getMainLooper());
    private static final HashMap<Long, View> VIEWS = new HashMap<>();
    private static final HashMap<String, Bitmap> IMAGES = new HashMap<>();
    private static final HashMap<String, Bitmap> ICONS = new HashMap<>();

    private static PatchworkActivity activity;
    private static Flex root;
    private static Drawer frame;
    private static float density = 1f;

    static {
        System.loadLibrary("patchwork_android");
    }

    private Loom() {}

    static native void nativeStart(PatchworkActivity activity, String filesDir, boolean dark);

    static native void nativeEvent(long id, int kind, String text, float x, float y);

    static native int[] nativeSvg(String path, int px);

    static native void nativeCamera(byte[] luma, int width, int height);

    /** Makes the view the screen is built in, for a new activity. */
    static View attach(PatchworkActivity owner) {
        activity = owner;
        density = owner.getResources().getDisplayMetrics().density;
        VIEWS.clear();
        root = new Flex(owner);
        root.axis = Flex.DEPTH;
        root.justify = Flex.STRETCH;
        frame = new Drawer(owner);
        frame.addView(
                root,
                new android.widget.FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        return frame;
    }

    static void send(long id, int kind, String text, float x, float y) {
        try {
            nativeEvent(id, kind, text, x, y);
        } catch (UnsatisfiedLinkError notYet) {
            Log.w(TAG, "the guest is not running");
        }
    }

    static void frame(byte[] data) {
        UI.post(() -> apply(data));
    }

    static void image(String key, byte[] data) {
        Bitmap bitmap = BitmapFactory.decodeByteArray(data, 0, data.length);
        UI.post(
                () -> {
                    if (bitmap == null) {
                        IMAGES.remove(key);
                    } else {
                        IMAGES.put(key, bitmap);
                    }
                    for (View view : VIEWS.values()) {
                        N n = node(view);
                        if (n != null && ("data:" + key).equals(n.src)) {
                            n.dirtyImage = true;
                            finish(view, n);
                        }
                    }
                });
    }

    static void call(String method, String arg) {
        UI.post(
                () -> {
                    if (activity != null) {
                        activity.call(method, arg);
                    }
                });
    }

    static final class N {
        long id;
        int kind;
        int listen;
        final Flex.LP lp = new Flex.LP();
        Flex inner;
        int[] pad = {-1, -1, -1, -1, -1, -1, -1};
        Integer background;
        Integer borderColor;
        Integer press;
        float radius;
        float borderWidth;
        boolean clip;
        Object morph;
        String text = "";
        String runs;
        String links;
        Integer linkColor;
        Integer codeBackground;
        String src;
        Integer tint;
        String value;
        long valueSeq = Long.MIN_VALUE;
        boolean focused;
        boolean applying;
        boolean stick;
        long scrollEnd = Long.MIN_VALUE;
        boolean atBottom = true;
        boolean nearTop;
        boolean dirtyBox;
        boolean dirtyText;
        boolean dirtyPad;
        boolean dirtyImage;
        boolean dirtyListen;
        boolean dirtyInput;
        String inputKind = "text";
        boolean multiline;
        int maxLines;
    }

    private static N node(View view) {
        Object tag = view.getTag();
        return tag instanceof N ? (N) tag : null;
    }

    private static final class Reader {
        final ByteBuffer buf;

        Reader(byte[] data) {
            buf = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN);
        }

        int u8() {
            return buf.get() & 0xff;
        }

        long u64() {
            return buf.getLong();
        }

        String str() {
            int len = (int) buf.getLong();
            byte[] bytes = new byte[len];
            buf.get(bytes);
            return new String(bytes, StandardCharsets.UTF_8);
        }

        Object value() {
            int tag = u8();
            switch (tag) {
                case 0:
                    return u8() != 0;
                case 1:
                    return buf.getLong();
                case 2:
                    return Float.intBitsToFloat(buf.getInt());
                case 3:
                    return str();
                case 4:
                    int rgba = buf.getInt();
                    return Integer.valueOf((rgba >>> 8) | (rgba << 24));
                default:
                    throw new IllegalStateException("unknown value tag " + tag);
            }
        }

        ArrayList<Object> props() {
            long count = u64();
            ArrayList<Object> out = new ArrayList<>();
            for (long i = 0; i < count; i++) {
                out.add(str());
                out.add(value());
            }
            return out;
        }
    }

    private static void apply(byte[] data) {
        if (activity == null) {
            return;
        }
        Reader r = new Reader(data);
        try {
            if (r.u8() != 'L' || r.u8() != 'O' || r.u8() != 'O' || r.u8() != 'M') {
                Log.e(TAG, "not a Loom frame");
                return;
            }
            r.u8();
            long count = r.u64();
            for (long i = 0; i < count; i++) {
                int tag = r.u8();
                switch (tag) {
                    case 1:
                        insert(r.u64(), r.u64(), r.u64(), r.u8(), r.props());
                        break;
                    case 2:
                        remove(r.u64());
                        break;
                    case 3:
                        move(r.u64(), r.u64(), r.u64());
                        break;
                    case 4:
                        update(r.u64(), r.props(), r);
                        break;
                    default:
                        Log.e(TAG, "unknown op " + tag);
                        return;
                }
            }
        } catch (RuntimeException broken) {
            Log.e(TAG, "a frame did not apply", broken);
        }
    }

    private static ViewGroup container(long parent) {
        if (parent == 0) {
            return root;
        }
        View view = VIEWS.get(parent);
        if (view == null) {
            return null;
        }
        N n = node(view);
        if (n != null && n.inner != null) {
            return n.inner;
        }
        return view instanceof ViewGroup ? (ViewGroup) view : null;
    }

    private static void insert(long parent, long index, long id, int kind, ArrayList<Object> props) {
        Context cx = activity;
        N n = new N();
        n.id = id;
        n.kind = kind;
        View view;
        switch (kind) {
            case K_TEXT:
                TextView text = new TextView(cx);
                text.setIncludeFontPadding(false);
                view = text;
                break;
            case K_IMAGE:
                ImageView image = new ImageView(cx);
                image.setScaleType(ImageView.ScaleType.FIT_CENTER);
                view = image;
                break;
            case K_INPUT:
                view = input(cx, n);
                break;
            case K_CANVAS:
                view = new View(cx);
                break;
            case K_SCROLL:
                view = scroll(cx, n, "horizontal".equals(find(props, "axis")));
                break;
            case K_MEDIA:
                view = "camera".equals(find(props, "src")) ? new Scanner(cx) : new View(cx);
                break;
            default:
                Flex flex = new Flex(cx);
                if (kind == K_OVERLAY) {
                    flex.axis = Flex.DEPTH;
                }
                view = flex;
                break;
        }
        view.setTag(n);
        view.setLayoutParams(n.lp);
        VIEWS.put(id, view);
        for (int i = 0; i < props.size(); i += 2) {
            prop(view, n, (String) props.get(i), props.get(i + 1));
        }
        finish(view, n);
        ViewGroup into = container(parent);
        if (into != null) {
            into.addView(view, (int) Math.min(index, into.getChildCount()));
        }
    }

    private static Object find(ArrayList<Object> props, String name) {
        for (int i = 0; i < props.size(); i += 2) {
            if (name.equals(props.get(i))) {
                return props.get(i + 1);
            }
        }
        return null;
    }

    private static void remove(long id) {
        View view = VIEWS.get(id);
        if (view == null) {
            return;
        }
        if (view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
        forget(view);
    }

    private static void forget(View view) {
        if (frame != null) {
            frame.drop(view);
        }
        N n = node(view);
        if (n != null) {
            VIEWS.remove(n.id);
        }
        if (view instanceof Scanner) {
            ((Scanner) view).stop();
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                forget(group.getChildAt(i));
            }
        }
    }

    private static void move(long parent, long id, long index) {
        View view = VIEWS.get(id);
        ViewGroup into = container(parent);
        if (view == null || into == null) {
            return;
        }
        if (view.getParent() instanceof ViewGroup) {
            ((ViewGroup) view.getParent()).removeView(view);
        }
        into.addView(view, (int) Math.min(index, into.getChildCount()));
    }

    private static void update(long id, ArrayList<Object> set, Reader r) {
        long removed = r.u64();
        ArrayList<String> gone = new ArrayList<>();
        for (long i = 0; i < removed; i++) {
            gone.add(r.str());
        }
        View view = VIEWS.get(id);
        if (view == null) {
            return;
        }
        N n = node(view);
        if (n == null) {
            return;
        }
        for (int i = 0; i < set.size(); i += 2) {
            prop(view, n, (String) set.get(i), set.get(i + 1));
        }
        for (String name : gone) {
            prop(view, n, name, null);
        }
        finish(view, n);
        view.requestLayout();
    }

    private static float num(Object value, float fallback) {
        if (value instanceof Float) {
            return (Float) value;
        }
        if (value instanceof Long) {
            return (Long) value;
        }
        return fallback;
    }

    private static int px(float dp) {
        return Math.round(dp * density);
    }

    private static int size(Object value, int fallback) {
        if (value == null) {
            return fallback;
        }
        float dp = num(value, -2);
        if (dp < 0) {
            return dp > -1.5f ? Flex.LP.FILL : Flex.LP.WRAP;
        }
        return px(dp);
    }

    private static int edge(Object value) {
        return value == null ? Flex.LP.NONE : px(num(value, 0));
    }

    private static int alignment(Object value, int fallback) {
        if (!(value instanceof String)) {
            return fallback;
        }
        switch ((String) value) {
            case "center":
                return Flex.CENTER;
            case "end":
                return Flex.END;
            case "stretch":
                return Flex.STRETCH;
            case "space-between":
                return Flex.BETWEEN;
            default:
                return Flex.START;
        }
    }

    private static Flex flex(View view, N n) {
        if (n.inner != null) {
            return n.inner;
        }
        return view instanceof Flex ? (Flex) view : null;
    }

    private static void prop(View view, N n, String name, Object value) {
        Flex.LP lp = n.lp;
        switch (name) {
            case "listen":
                n.listen = value == null ? 0 : (int) num(value, 0);
                n.dirtyListen = true;
                n.dirtyBox = true;
                return;
            case "width":
                lp.width = size(value, Flex.LP.WRAP);
                return;
            case "height":
                lp.height = size(value, Flex.LP.WRAP);
                return;
            case "min_width":
                lp.minWidth = value == null ? 0 : px(num(value, 0));
                return;
            case "min_height":
                lp.minHeight = value == null ? 0 : px(num(value, 0));
                return;
            case "max_width":
                lp.maxWidth = value == null ? Integer.MAX_VALUE : px(num(value, 0));
                return;
            case "max_height":
                lp.maxHeight = value == null ? Integer.MAX_VALUE : px(num(value, 0));
                return;
            case "grow":
                lp.grow = num(value, 0);
                return;
            case "align_self":
                lp.alignSelf = alignment(value, Flex.UNSET);
                return;
            case "absolute":
                lp.absolute = Boolean.TRUE.equals(value);
                return;
            case "top":
                lp.top = edge(value);
                return;
            case "left":
                lp.left = edge(value);
                return;
            case "right":
                lp.right = edge(value);
                return;
            case "bottom":
                lp.bottom = edge(value);
                return;
            case "axis":
                Flex f = flex(view, n);
                if (f != null && n.kind != K_OVERLAY) {
                    f.axis =
                            "horizontal".equals(value)
                                    ? Flex.HORIZONTAL
                                    : "depth".equals(value) ? Flex.DEPTH : Flex.VERTICAL;
                }
                return;
            case "gap":
                Flex g = flex(view, n);
                if (g != null) {
                    g.gap = value == null ? 0 : px(num(value, 0));
                }
                return;
            case "align":
                Flex a = flex(view, n);
                if (a != null) {
                    a.align = alignment(value, Flex.STRETCH);
                }
                if (view instanceof TextView) {
                    n.dirtyText = true;
                }
                return;
            case "justify":
                Flex j = flex(view, n);
                if (j != null) {
                    j.justify = alignment(value, Flex.START);
                }
                return;
            case "padding":
                n.pad[0] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_h":
                n.pad[1] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_v":
                n.pad[2] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_left":
                n.pad[3] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_top":
                n.pad[4] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_right":
                n.pad[5] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "padding_bottom":
                n.pad[6] = value == null ? -1 : px(num(value, 0));
                n.dirtyPad = true;
                return;
            case "background":
                n.background = value instanceof Integer ? (Integer) value : null;
                n.dirtyBox = true;
                return;
            case "radius":
                n.radius = value == null ? 0 : px(num(value, 0));
                n.dirtyBox = true;
                return;
            case "border_width":
                n.borderWidth = value == null ? 0 : px(num(value, 0));
                n.dirtyBox = true;
                return;
            case "border_color":
                n.borderColor = value instanceof Integer ? (Integer) value : null;
                n.dirtyBox = true;
                return;
            case "press":
                n.press = value instanceof Integer ? (Integer) value : null;
                n.dirtyBox = true;
                return;
            case "clip":
                n.clip = Boolean.TRUE.equals(value);
                n.dirtyBox = true;
                return;
            case "opacity":
                view.setAlpha(value == null ? 1f : num(value, 1f));
                return;
            case "hidden":
                view.setVisibility(Boolean.TRUE.equals(value) ? View.GONE : View.VISIBLE);
                return;
            case "morph":
                if (n.morph != null && !n.morph.equals(value) && view instanceof Flex) {
                    ((Flex) view).morph(MORPH_MS);
                }
                n.morph = value;
                return;
            case "sheet":
                if (view instanceof Flex && ((Flex) view).sheet == null) {
                    ((Flex) view).sheet = new Sheet((Flex) view, n.id);
                }
                return;
            case "drawer":
                if (frame != null) {
                    frame.layer(view, num(value, 0) > 0.5f);
                }
                return;
            case "translate_y":
                view.setTranslationY(value == null ? 0 : px(num(value, 0)));
                return;
            case "label":
                view.setContentDescription(value instanceof String ? (String) value : null);
                return;
            default:
                break;
        }
        if (view instanceof TextView) {
            textProp((TextView) view, n, name, value);
        } else if (view instanceof ImageView) {
            imageProp(n, name, value);
        } else if (n.inner != null) {
            scrollProp(view, n, name, value);
        }
    }

    private static void textProp(TextView view, N n, String name, Object value) {
        switch (name) {
            case "text":
                n.text = value instanceof String ? (String) value : "";
                n.dirtyText = true;
                return;
            case "runs":
                n.runs = value instanceof String ? (String) value : null;
                n.dirtyText = true;
                return;
            case "links":
                n.links = value instanceof String ? (String) value : null;
                n.dirtyText = true;
                return;
            case "link_color":
                n.linkColor = value instanceof Integer ? (Integer) value : null;
                n.dirtyText = true;
                return;
            case "code_background":
                n.codeBackground = value instanceof Integer ? (Integer) value : null;
                n.dirtyText = true;
                return;
            case "foreground":
                view.setTextColor(value instanceof Integer ? (Integer) value : Color.BLACK);
                if (view instanceof EditText && value instanceof Integer) {
                    GradientDrawable caret = new GradientDrawable();
                    caret.setColor(0xFF000000 | (Integer) value);
                    caret.setSize(px(2), 0);
                    view.setTextCursorDrawable(caret);
                }
                return;
            case "placeholder":
                view.setHint(value instanceof String ? (String) value : null);
                return;
            case "placeholder_color":
                if (value instanceof Integer) {
                    view.setHintTextColor((Integer) value);
                }
                return;
            case "font_size":
                view.setTextSize(TypedValue.COMPLEX_UNIT_DIP, num(value, 14));
                return;
            case "font_weight":
                boolean bold = num(value, 400) >= 600;
                view.setTypeface(view.getTypeface(), bold ? Typeface.BOLD : Typeface.NORMAL);
                if (!bold) {
                    view.setTypeface(Typeface.create(view.getTypeface(), Typeface.NORMAL));
                }
                return;
            case "font_family":
                view.setTypeface(
                        "mono".equals(value) ? Typeface.MONOSPACE : Typeface.DEFAULT);
                return;
            case "max_lines":
                n.maxLines = value == null ? 0 : (int) num(value, 0);
                if (view instanceof EditText) {
                    n.dirtyInput = true;
                } else if (n.maxLines > 0) {
                    view.setMaxLines(n.maxLines);
                    view.setEllipsize(TextUtils.TruncateAt.END);
                } else {
                    view.setMaxLines(Integer.MAX_VALUE);
                    view.setEllipsize(null);
                }
                return;
            case "line_height":
                if (value != null) {
                    view.setLineHeight(px(num(value, 0)));
                }
                return;
            case "text_align":
                view.setGravity(
                        "center".equals(value)
                                ? Gravity.CENTER_HORIZONTAL
                                : "end".equals(value) ? Gravity.END : Gravity.START);
                return;
            case "selectable":
                view.setTextIsSelectable(Boolean.TRUE.equals(value));
                return;
            case "value":
                n.value = value instanceof String ? (String) value : "";
                n.dirtyInput = true;
                return;
            case "value_seq":
                long seq = (long) num(value, 0);
                if (seq != n.valueSeq) {
                    n.valueSeq = seq;
                    n.applying = true;
                }
                n.dirtyInput = true;
                return;
            case "multiline":
                n.multiline = Boolean.TRUE.equals(value);
                n.dirtyInput = true;
                return;
            case "input":
                n.inputKind = value instanceof String ? (String) value : "text";
                n.dirtyInput = true;
                return;
            case "action":
                ((TextView) view).setImeOptions(action(value));
                return;
            case "focused":
                boolean want = Boolean.TRUE.equals(value);
                if (want != n.focused) {
                    n.focused = want;
                    focus(view, want);
                }
                return;
            default:
                return;
        }
    }

    private static int action(Object value) {
        if (!(value instanceof String)) {
            return EditorInfo.IME_ACTION_UNSPECIFIED;
        }
        switch ((String) value) {
            case "send":
                return EditorInfo.IME_ACTION_SEND;
            case "go":
                return EditorInfo.IME_ACTION_GO;
            case "search":
                return EditorInfo.IME_ACTION_SEARCH;
            case "next":
                return EditorInfo.IME_ACTION_NEXT;
            default:
                return EditorInfo.IME_ACTION_DONE;
        }
    }

    private static void focus(View view, boolean want) {
        InputMethodManager imm =
                (InputMethodManager) view.getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (want) {
            view.post(
                    () -> {
                        view.requestFocus();
                        if (imm != null) {
                            imm.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT);
                        }
                    });
        } else {
            view.clearFocus();
            if (imm != null) {
                imm.hideSoftInputFromWindow(view.getWindowToken(), 0);
            }
        }
    }

    private static void imageProp(N n, String name, Object value) {
        switch (name) {
            case "src":
                n.src = value instanceof String ? (String) value : null;
                n.dirtyImage = true;
                return;
            case "tint":
                n.tint = value instanceof Integer ? (Integer) value : null;
                n.dirtyImage = true;
                return;
            case "fit":
                n.dirtyImage = true;
                return;
            default:
                return;
        }
    }

    private static void scrollProp(View view, N n, String name, Object value) {
        switch (name) {
            case "stick_bottom":
                n.stick = Boolean.TRUE.equals(value);
                return;
            case "scroll_end":
                long token = (long) num(value, 0);
                if (token != n.scrollEnd) {
                    boolean first = n.scrollEnd == Long.MIN_VALUE;
                    n.scrollEnd = token;
                    if (!first || n.stick) {
                        n.atBottom = true;
                        view.post(() -> toBottom(view, n, !first));
                    }
                }
                return;
            default:
                return;
        }
    }

    private static void finish(View view, N n) {
        if (n.dirtyPad) {
            n.dirtyPad = false;
            int all = Math.max(0, n.pad[0]);
            int h = n.pad[1] >= 0 ? n.pad[1] : all;
            int v = n.pad[2] >= 0 ? n.pad[2] : all;
            View target = n.inner != null ? n.inner : view;
            target.setPadding(
                    n.pad[3] >= 0 ? n.pad[3] : h,
                    n.pad[4] >= 0 ? n.pad[4] : v,
                    n.pad[5] >= 0 ? n.pad[5] : h,
                    n.pad[6] >= 0 ? n.pad[6] : v);
        }
        if (n.dirtyListen) {
            n.dirtyListen = false;
            listen(view, n);
        }
        if (n.dirtyBox) {
            n.dirtyBox = false;
            box(view, n);
        }
        if (n.dirtyInput && view instanceof EditText) {
            n.dirtyInput = false;
            inputState((EditText) view, n);
        }
        if (n.dirtyText && view instanceof TextView && !(view instanceof EditText)) {
            n.dirtyText = false;
            spans((TextView) view, n);
        }
        if (n.dirtyImage && view instanceof ImageView) {
            n.dirtyImage = false;
            picture((ImageView) view, n);
        }
    }

    private static void listen(View view, N n) {
        long id = n.id;
        if ((n.listen & L_ACTIVATE) != 0) {
            view.setOnClickListener(v -> send(id, ACTIVATE, null, 0, 0));
        } else if (!(view instanceof EditText)) {
            view.setOnClickListener(null);
            view.setClickable(false);
        }
        if ((n.listen & L_KEY) != 0 && !(view instanceof EditText)) {
            view.setOnLongClickListener(
                    v -> {
                        send(id, LONG, null, 0, 0);
                        return true;
                    });
        } else if (!(view instanceof EditText)) {
            view.setOnLongClickListener(null);
            view.setLongClickable(false);
        }
        if (view instanceof TextView && !(view instanceof EditText)) {
            n.dirtyText = true;
        }
    }

    private static void box(View view, N n) {
        boolean pressable = (n.listen & L_ACTIVATE) != 0 || (n.listen & L_KEY) != 0;
        Drawable content = null;
        if (n.background != null || n.borderColor != null) {
            GradientDrawable shape = new GradientDrawable();
            shape.setColor(n.background != null ? n.background : Color.TRANSPARENT);
            shape.setCornerRadius(n.radius);
            if (n.borderColor != null && n.borderWidth > 0) {
                shape.setStroke(Math.round(n.borderWidth), n.borderColor);
            }
            content = shape;
        }
        if (pressable && n.press != null && !(view instanceof EditText)) {
            GradientDrawable mask = new GradientDrawable();
            mask.setColor(Color.WHITE);
            mask.setCornerRadius(n.radius);
            view.setBackground(
                    new RippleDrawable(ColorStateList.valueOf(n.press), content, mask));
        } else if (content != null) {
            view.setBackground(content);
        } else {
            view.setBackground(view instanceof EditText ? null : new ColorDrawable(0));
        }
        if (n.clip && n.radius > 0) {
            view.setClipToOutline(true);
        } else {
            view.setClipToOutline(false);
        }
    }

    private static void spans(TextView view, N n) {
        String text = n.text == null ? "" : n.text;
        if (n.runs == null || n.runs.isEmpty()) {
            view.setText(text);
            view.setMovementMethod(null);
            return;
        }
        SpannableString spannable = new SpannableString(text);
        String[] links = n.links == null ? new String[0] : n.links.split("\n", -1);
        int link = 0;
        boolean clickable = false;
        int len = text.length();
        for (String run : n.runs.split(";")) {
            String[] parts = run.split(",");
            if (parts.length < 3) {
                continue;
            }
            int start;
            int end;
            int style;
            try {
                start = Math.max(0, Math.min(len, Integer.parseInt(parts[0])));
                end = Math.max(start, Math.min(len, Integer.parseInt(parts[1])));
                style = Integer.parseInt(parts[2]);
            } catch (NumberFormatException bad) {
                continue;
            }
            int flags = Spanned.SPAN_EXCLUSIVE_EXCLUSIVE;
            if ((style & 1) != 0) {
                spannable.setSpan(new StyleSpan(Typeface.BOLD), start, end, flags);
            }
            if ((style & 2) != 0) {
                spannable.setSpan(new StyleSpan(Typeface.ITALIC), start, end, flags);
            }
            if ((style & 4) != 0) {
                spannable.setSpan(new TypefaceSpan("monospace"), start, end, flags);
                if (n.codeBackground != null) {
                    spannable.setSpan(
                            new BackgroundColorSpan(n.codeBackground), start, end, flags);
                }
            }
            if ((style & 16) != 0) {
                spannable.setSpan(new StrikethroughSpan(), start, end, flags);
            }
            if ((style & 8) != 0) {
                String url = link < links.length ? links[link] : "";
                link++;
                Integer color = n.linkColor;
                long id = n.id;
                boolean report = (n.listen & L_TEXT) != 0;
                spannable.setSpan(
                        new ClickableSpan() {
                            @Override
                            public void onClick(View widget) {
                                if (report) {
                                    send(id, TEXT, url, 0, 0);
                                } else if (activity != null) {
                                    activity.call("open_url", url);
                                }
                            }

                            @Override
                            public void updateDrawState(TextPaint paint) {
                                if (color != null) {
                                    paint.setColor(color);
                                }
                                paint.setUnderlineText(false);
                            }
                        },
                        start,
                        end,
                        flags);
                if (color != null) {
                    spannable.setSpan(new ForegroundColorSpan(color), start, end, flags);
                }
                clickable = true;
            }
        }
        view.setText(spannable);
        view.setMovementMethod(clickable ? LinkMovementMethod.getInstance() : null);
        if (clickable && (n.listen & L_ACTIVATE) == 0) {
            view.setClickable(false);
            view.setLongClickable(false);
        }
    }

    private static EditText input(Context cx, N n) {
        EditText edit = new EditText(cx);
        edit.setBackground(null);
        edit.setIncludeFontPadding(false);
        edit.setPadding(0, 0, 0, 0);
        long id = n.id;
        edit.addTextChangedListener(
                new TextWatcher() {
                    @Override
                    public void beforeTextChanged(CharSequence s, int a, int b, int c) {}

                    @Override
                    public void onTextChanged(CharSequence s, int a, int b, int c) {}

                    @Override
                    public void afterTextChanged(Editable s) {
                        if (n.applying || (n.listen & L_TEXT) == 0) {
                            return;
                        }
                        n.value = s.toString();
                        send(id, TEXT, n.value, 0, 0);
                    }
                });
        edit.setOnFocusChangeListener(
                (v, has) -> {
                    n.focused = has;
                    if ((n.listen & L_FOCUS) != 0) {
                        send(id, has ? FOCUS : BLUR, null, 0, 0);
                    }
                });
        edit.setOnEditorActionListener(
                (v, actionId, event) -> {
                    if ((n.listen & L_KEY) == 0) {
                        return false;
                    }
                    send(id, SUBMIT, null, 0, 0);
                    return true;
                });
        return edit;
    }

    private static void inputState(EditText edit, N n) {
        int type;
        switch (n.inputKind) {
            case "password":
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
                break;
            case "number":
                type = InputType.TYPE_CLASS_NUMBER;
                break;
            case "uri":
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                break;
            case "code":
                type =
                        InputType.TYPE_CLASS_TEXT
                                | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                break;
            default:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
                break;
        }
        if (n.multiline) {
            type |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
        }
        if (edit.getInputType() != type) {
            edit.setInputType(type);
        }
        if (n.multiline) {
            edit.setMinLines(1);
            edit.setMaxLines(n.maxLines > 0 ? n.maxLines : 6);
            edit.setHorizontallyScrolling(false);
        } else {
            edit.setSingleLine(true);
        }
        String want = n.value == null ? "" : n.value;
        if (n.applying || !edit.hasFocus()) {
            if (!want.equals(edit.getText().toString())) {
                boolean was = n.applying;
                n.applying = true;
                edit.setText(want);
                edit.setSelection(want.length());
                n.applying = was;
            }
        }
        n.applying = false;
    }

    private static ScrollView scroll(Context cx, N n, boolean horizontal) {
        Flex inner = new Flex(cx);
        n.inner = inner;
        FrameLayout.LayoutParams fill =
                new FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        if (horizontal) {
            inner.axis = Flex.HORIZONTAL;
            HorizontalScrollView h = new HorizontalScrollView(cx);
            h.setHorizontalScrollBarEnabled(false);
            h.setFillViewport(true);
            h.addView(
                    inner,
                    new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.MATCH_PARENT));
            Holder holder = new Holder(cx, h);
            return holder;
        }
        ScrollView view = new ScrollView(cx);
        view.setFillViewport(true);
        view.setVerticalScrollBarEnabled(false);
        view.setOverScrollMode(View.OVER_SCROLL_IF_CONTENT_SCROLLS);
        view.addView(inner, fill);
        view.setOnScrollChangeListener((v, x, y, ox, oy) -> scrolled(view, n));
        inner.addOnLayoutChangeListener(
                (v, l, t, r, b, ol, ot, or, ob) -> {
                    if (n.stick && n.atBottom && b - t != ob - ot) {
                        view.post(() -> toBottom(view, n, false));
                    }
                });
        view.addOnLayoutChangeListener(
                (v, l, t, r, b, ol, ot, or, ob) -> {
                    if (n.stick && n.atBottom && b - t != ob - ot) {
                        view.post(() -> toBottom(view, n, false));
                    }
                });
        return view;
    }

    /** A sideways scroller, wrapped so it can be handled as the vertical one is. */
    private static final class Holder extends ScrollView {
        Holder(Context cx, HorizontalScrollView inside) {
            super(cx);
            setVerticalScrollBarEnabled(false);
            setFillViewport(true);
            addView(
                    inside,
                    new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT));
        }
    }

    private static void toBottom(View view, N n, boolean smooth) {
        if (!(view instanceof ScrollView) || n.inner == null) {
            return;
        }
        ScrollView sv = (ScrollView) view;
        int y = Math.max(0, n.inner.getHeight() - sv.getHeight());
        if (smooth) {
            sv.smoothScrollTo(0, y);
        } else {
            sv.scrollTo(0, y);
        }
    }

    private static void scrolled(ScrollView view, N n) {
        if (n.inner == null) {
            return;
        }
        int fromTop = view.getScrollY();
        int fromBottom = n.inner.getHeight() - (fromTop + view.getHeight());
        boolean bottom = fromBottom <= px(AT_BOTTOM_DP);
        boolean top = fromTop <= px(NEAR_TOP_DP);
        if (bottom != n.atBottom || top != n.nearTop) {
            n.atBottom = bottom;
            n.nearTop = top;
            if ((n.listen & L_SCROLL) != 0) {
                send(n.id, SCROLL, null, fromTop / density, Math.max(0, fromBottom) / density);
            }
        }
    }

    private static void picture(ImageView view, N n) {
        String src = n.src;
        Bitmap bitmap = null;
        boolean tintable = false;
        if (src != null && src.startsWith("icon:")) {
            bitmap = svg("icons/" + src.substring(5) + ".svg", n);
            tintable = true;
        } else if (src != null && src.startsWith("svg:")) {
            bitmap = svg(src.substring(4), n);
        } else if (src != null && src.startsWith("data:")) {
            bitmap = IMAGES.get(src.substring(5));
        }
        view.setImageBitmap(bitmap);
        if (tintable && n.tint != null) {
            view.setColorFilter(n.tint, PorterDuff.Mode.SRC_IN);
        } else if (n.tint != null) {
            view.setColorFilter(n.tint, PorterDuff.Mode.SRC_IN);
        } else {
            view.clearColorFilter();
        }
    }

    private static Bitmap svg(String path, N n) {
        int side = Math.max(n.lp.width, n.lp.height);
        if (side <= 0) {
            side = px(20);
        }
        String key = path + "@" + side;
        Bitmap cached = ICONS.get(key);
        if (cached != null) {
            return cached;
        }
        int[] pixels;
        try {
            pixels = nativeSvg(path, side);
        } catch (UnsatisfiedLinkError notYet) {
            return null;
        }
        if (pixels == null || pixels.length != side * side) {
            return null;
        }
        Bitmap bitmap = Bitmap.createBitmap(pixels, side, side, Bitmap.Config.ARGB_8888);
        ICONS.put(key, bitmap);
        return bitmap;
    }
}
