package dev.patchwork.ade.android;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.view.MotionEvent;
import android.view.VelocityTracker;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.animation.PathInterpolator;

/**
 * A panel the guest marks with a `sheet` property, which rises from the bottom of the screen
 * when it appears and follows the finger down. Let go far enough or fast enough and it slides
 * away and the guest hears `dismiss`; otherwise it settles back. The scrim is the view before
 * the panel in its parent, and fades as the panel goes.
 */
final class Sheet {
    private static final float FLING_DP = 800f;
    private static final float AWAY = 0.3f;
    private static final long RISE_MS = 300;
    private static final long SETTLE_MS = 250;
    private static final PathInterpolator EASE = new PathInterpolator(0.2f, 0f, 0f, 1f);

    private final Flex panel;
    private final long id;
    private final int slop;
    private final float density;
    private ValueAnimator settle;
    private VelocityTracker velocity;
    private float downX;
    private float downY;
    private float startY;
    private boolean tracking;
    private boolean dragging;
    private boolean risen;
    private boolean gone;

    Sheet(Flex panel, long id) {
        this.panel = panel;
        this.id = id;
        slop = ViewConfiguration.get(panel.getContext()).getScaledTouchSlop();
        density = panel.getResources().getDisplayMetrics().density;
        panel.setVisibility(View.INVISIBLE);
        panel.addOnLayoutChangeListener(
                (v, l, t, r, b, ol, ot, or, ob) -> {
                    if (!risen && b > t) {
                        risen = true;
                        panel.setVisibility(View.VISIBLE);
                        place(b - t);
                        settleTo(0f, RISE_MS, false);
                    }
                });
    }

    private View scrim() {
        if (!(panel.getParent() instanceof ViewGroup)) {
            return null;
        }
        ViewGroup parent = (ViewGroup) panel.getParent();
        int at = parent.indexOfChild(panel);
        return at > 0 ? parent.getChildAt(at - 1) : null;
    }

    private void place(float y) {
        panel.setTranslationY(y);
        View scrim = scrim();
        int height = panel.getHeight();
        if (scrim != null && height > 0) {
            scrim.setAlpha(Math.max(0f, Math.min(1f, 1f - y / height)));
        }
    }

    private void stopSettling() {
        if (settle != null) {
            settle.cancel();
            settle = null;
        }
    }

    private void settleTo(float target, long ms, boolean away) {
        stopSettling();
        ValueAnimator animator = ValueAnimator.ofFloat(panel.getTranslationY(), target);
        animator.setDuration(ms);
        animator.setInterpolator(EASE);
        animator.addUpdateListener(a -> place((float) a.getAnimatedValue()));
        if (away) {
            animator.addListener(
                    new AnimatorListenerAdapter() {
                        private boolean cancelled;

                        @Override
                        public void onAnimationCancel(Animator animation) {
                            cancelled = true;
                        }

                        @Override
                        public void onAnimationEnd(Animator animation) {
                            if (!cancelled) {
                                Loom.send(id, Loom.DISMISS, null, 0, 0);
                            }
                        }
                    });
        }
        settle = animator;
        animator.start();
    }

    /** Whether the panel takes the gesture from its children. */
    boolean intercept(MotionEvent event) {
        return track(event);
    }

    /** Whether the panel used `event`, which its children left to it. */
    boolean touch(MotionEvent event) {
        boolean taken = track(event);
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            return !gone;
        }
        return taken || tracking;
    }

    private boolean track(MotionEvent event) {
        if (gone) {
            return false;
        }
        float x = event.getRawX();
        float y = event.getRawY();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                if (velocity != null) {
                    velocity.recycle();
                }
                velocity = VelocityTracker.obtain();
                velocity.addMovement(event);
                downX = x;
                downY = y;
                tracking = !scrollsUp(panel, event.getX(), event.getY());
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
                place(Math.max(0f, y - startY));
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                if (!dragging) {
                    tracking = false;
                    return false;
                }
                dragging = false;
                tracking = false;
                float speed = 0;
                if (event.getActionMasked() == MotionEvent.ACTION_UP && velocity != null) {
                    velocity.addMovement(event);
                    velocity.computeCurrentVelocity(1000);
                    speed = velocity.getYVelocity() / density;
                }
                float height = panel.getHeight();
                boolean away =
                        event.getActionMasked() == MotionEvent.ACTION_UP
                                && (speed > FLING_DP
                                        || (speed >= -FLING_DP
                                                && panel.getTranslationY() > height * AWAY));
                if (away) {
                    gone = true;
                    settleTo(height, SETTLE_MS, true);
                } else {
                    settleTo(0f, SETTLE_MS, false);
                }
                return true;
            default:
                return false;
        }
    }

    private boolean begin(float x, float y) {
        float dx = x - downX;
        float dy = y - downY;
        if (Math.abs(dx) > slop && Math.abs(dx) > Math.abs(dy)) {
            tracking = false;
            return false;
        }
        if (dy < -slop) {
            tracking = false;
            return false;
        }
        if (dy <= slop) {
            return false;
        }
        stopSettling();
        dragging = true;
        startY = y - panel.getTranslationY();
        if (panel.getParent() != null) {
            panel.getParent().requestDisallowInterceptTouchEvent(true);
        }
        return true;
    }

    /** Whether a view under `x`, `y` in `group` can scroll back up. */
    private static boolean scrollsUp(ViewGroup group, float x, float y) {
        for (int i = group.getChildCount() - 1; i >= 0; i--) {
            View child = group.getChildAt(i);
            if (child.getVisibility() != View.VISIBLE) {
                continue;
            }
            float cx = x + group.getScrollX() - child.getLeft() - child.getTranslationX();
            float cy = y + group.getScrollY() - child.getTop() - child.getTranslationY();
            if (cx < 0 || cy < 0 || cx >= child.getWidth() || cy >= child.getHeight()) {
                continue;
            }
            if (child.canScrollVertically(-1)) {
                return true;
            }
            if (child instanceof ViewGroup && scrollsUp((ViewGroup) child, cx, cy)) {
                return true;
            }
        }
        return false;
    }
}
