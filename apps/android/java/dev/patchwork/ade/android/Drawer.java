package dev.patchwork.ade.android;

import android.animation.ValueAnimator;
import android.content.Context;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.animation.DecelerateInterpolator;
import android.widget.FrameLayout;
import java.util.List;

/**
 * The app's screen, which brings the app's menu out with a swipe to the right and puts it away
 * with a swipe to the left. The menu follows the finger and settles open or shut when it lets
 * go, and the guest hears which.
 *
 * <p>The menu's layer is the view the guest marks with a `drawer` property: a scrim first, then
 * a row whose first child is the menu itself.
 */
final class Drawer extends FrameLayout {
    private static final float FLING_DP = 600f;
    private static final long SETTLE_MS = 240;
    private static final float SIDEWAYS = 1.5f;

    private final int slop;
    private final float density;
    private View layer;
    private float shown;
    private boolean open;
    private ValueAnimator settle;
    private VelocityTracker velocity;
    private float downX;
    private float downY;
    private float startX;
    private float startShown;
    private boolean tracking;
    private boolean dragging;
    private boolean typing;
    private int sliding;

    Drawer(Context context) {
        super(context);
        slop = ViewConfiguration.get(context).getScaledTouchSlop();
        density = context.getResources().getDisplayMetrics().density;
        getViewTreeObserver().addOnGlobalLayoutListener(this::keyboardMoved);
        setWindowInsetsAnimationCallback(
                new WindowInsetsAnimation.Callback(
                        WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    @Override
                    public void onPrepare(WindowInsetsAnimation animation) {
                        if (keyboardAnimation(animation)) {
                            sliding++;
                        }
                    }

                    @Override
                    public WindowInsetsAnimation.Bounds onStart(
                            WindowInsetsAnimation animation, WindowInsetsAnimation.Bounds bounds) {
                        if (keyboardAnimation(animation)) {
                            keyboardMoved();
                        }
                        return bounds;
                    }

                    @Override
                    public WindowInsets onProgress(
                            WindowInsets insets, List<WindowInsetsAnimation> running) {
                        fit(insets);
                        return insets;
                    }

                    @Override
                    public void onEnd(WindowInsetsAnimation animation) {
                        if (keyboardAnimation(animation)) {
                            sliding = Math.max(0, sliding - 1);
                            WindowInsets now = getRootWindowInsets();
                            if (now != null) {
                                fit(now);
                            }
                        }
                    }
                });
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        if (sliding == 0) {
            fit(insets);
        }
        return WindowInsets.CONSUMED;
    }

    private void fit(WindowInsets insets) {
        android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
        android.graphics.Insets keyboard = insets.getInsets(WindowInsets.Type.ime());
        int bottom = Math.max(bars.bottom, keyboard.bottom);
        if (getPaddingLeft() != bars.left
                || getPaddingTop() != bars.top
                || getPaddingRight() != bars.right
                || getPaddingBottom() != bottom) {
            setPadding(bars.left, bars.top, bars.right, bottom);
        }
    }

    private void keyboardMoved() {
        WindowInsets insets = getRootWindowInsets();
        if (insets == null) {
            return;
        }
        boolean up = insets.isVisible(WindowInsets.Type.ime());
        if (typing && !up) {
            View focused = findFocus();
            if (focused != null) {
                focused.clearFocus();
            }
        }
        typing = up;
    }

    private static boolean keyboardAnimation(WindowInsetsAnimation animation) {
        return (animation.getTypeMask() & WindowInsets.Type.ime()) != 0;
    }

    /** Takes `view` as the menu's layer, which the guest wants open or shut. */
    void layer(View view, boolean wantOpen) {
        if (view != layer) {
            stopSettling();
            layer = view;
            open = wantOpen;
            shown = wantOpen ? 1f : 0f;
            view.addOnLayoutChangeListener(
                    (v, l, t, r, b, ol, ot, or, ob) -> {
                        if (v == layer) {
                            show(shown);
                        }
                    });
            show(shown);
            return;
        }
        if (wantOpen != open && !dragging) {
            open = wantOpen;
            settleTo(wantOpen ? 1f : 0f);
        }
    }

    /** Forgets `view` when it was the menu's layer. */
    void drop(View view) {
        if (view == layer) {
            stopSettling();
            layer = null;
            dragging = false;
            tracking = false;
        }
    }

    private View slide() {
        if (!(layer instanceof ViewGroup) || ((ViewGroup) layer).getChildCount() < 2) {
            return null;
        }
        return ((ViewGroup) layer).getChildAt(1);
    }

    private float reach() {
        View slide = slide();
        if (slide instanceof ViewGroup && ((ViewGroup) slide).getChildCount() > 0) {
            return ((ViewGroup) slide).getChildAt(0).getWidth();
        }
        return slide == null ? 0 : slide.getWidth();
    }

    private void show(float share) {
        shown = share;
        if (layer == null) {
            return;
        }
        layer.setVisibility(share <= 0f ? INVISIBLE : VISIBLE);
        View slide = slide();
        if (slide == null) {
            return;
        }
        slide.setTranslationX(-reach() * (1f - share));
        ((ViewGroup) layer).getChildAt(0).setAlpha(share);
    }

    private void stopSettling() {
        if (settle != null) {
            settle.cancel();
            settle = null;
        }
    }

    private void settleTo(float target) {
        stopSettling();
        float from = shown;
        if (from == target) {
            show(target);
            return;
        }
        ValueAnimator animator = ValueAnimator.ofFloat(from, target);
        animator.setDuration((long) (SETTLE_MS * Math.abs(target - from)));
        animator.setInterpolator(new DecelerateInterpolator());
        animator.addUpdateListener(a -> show((float) a.getAnimatedValue()));
        settle = animator;
        animator.start();
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        return track(event);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        boolean taken = track(event);
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            return layer != null;
        }
        return taken || tracking;
    }

    private boolean track(MotionEvent event) {
        float x = event.getX();
        float y = event.getY();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                if (velocity != null) {
                    velocity.recycle();
                }
                velocity = VelocityTracker.obtain();
                velocity.addMovement(event);
                downX = x;
                downY = y;
                tracking = layer != null;
                dragging = false;
                return false;
            case MotionEvent.ACTION_MOVE:
                if (!tracking) {
                    return false;
                }
                if (velocity != null) {
                    velocity.addMovement(event);
                }
                if (!dragging && !begin(x, y)) {
                    return false;
                }
                float reach = reach();
                if (reach > 0) {
                    show(Math.max(0f, Math.min(1f, startShown + (x - startX) / reach)));
                }
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (!dragging) {
                    tracking = false;
                    return false;
                }
                boolean target = open;
                if (event.getActionMasked() == MotionEvent.ACTION_UP) {
                    float speed = 0;
                    if (velocity != null) {
                        velocity.addMovement(event);
                        velocity.computeCurrentVelocity(1000);
                        speed = velocity.getXVelocity() / density;
                    }
                    target = speed > FLING_DP || (speed >= -FLING_DP && shown > 0.5f);
                }
                dragging = false;
                tracking = false;
                settleTo(target ? 1f : 0f);
                if (target != open) {
                    open = target;
                    Loom.send(0, Loom.DRAWER, null, target ? 1 : 0, 0);
                }
                return true;
            default:
                return false;
        }
    }

    /** Whether the finger, now at `x`, `y`, has started a swipe that moves the menu. */
    private boolean begin(float x, float y) {
        float dx = x - downX;
        float dy = y - downY;
        if (Math.abs(dy) > slop && Math.abs(dy) * SIDEWAYS > Math.abs(dx)) {
            tracking = false;
            return false;
        }
        if (Math.abs(dx) <= slop || Math.abs(dx) < Math.abs(dy) * SIDEWAYS) {
            return false;
        }
        boolean opening = dx > 0;
        if (opening == open || (opening && scrollsBack(this, downX, downY))) {
            tracking = false;
            return false;
        }
        stopSettling();
        dragging = true;
        startX = x;
        startShown = shown;
        if (getParent() != null) {
            getParent().requestDisallowInterceptTouchEvent(true);
        }
        if (opening) {
            Loom.call("keyboard_hide", "");
        }
        return true;
    }

    /** Whether a view under `x`, `y` in `group` can scroll back to its start sideways. */
    private static boolean scrollsBack(ViewGroup group, float x, float y) {
        for (int i = group.getChildCount() - 1; i >= 0; i--) {
            View child = group.getChildAt(i);
            if (child.getVisibility() != VISIBLE) {
                continue;
            }
            float cx = x + group.getScrollX() - child.getLeft() - child.getTranslationX();
            float cy = y + group.getScrollY() - child.getTop() - child.getTranslationY();
            if (cx < 0 || cy < 0 || cx >= child.getWidth() || cy >= child.getHeight()) {
                continue;
            }
            if (child.canScrollHorizontally(-1)) {
                return true;
            }
            if (child instanceof ViewGroup && scrollsBack((ViewGroup) child, cx, cy)) {
                return true;
            }
        }
        return false;
    }
}
