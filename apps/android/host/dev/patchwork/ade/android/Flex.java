package dev.patchwork.ade.android;

import android.animation.ValueAnimator;
import android.content.Context;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.animation.LinearInterpolator;
import android.view.animation.PathInterpolator;
import android.widget.EditText;

/**
 * A container that lays its children along one axis, as Loom's stacks do: a gap between them,
 * spare room shared by their grow weights, and each placed across the axis by its alignment.
 * The depth axis piles them on top of each other instead. A child marked absolute is placed by
 * its edges and takes no room.
 */
final class Flex extends ViewGroup {
    static final int VERTICAL = 0;
    static final int HORIZONTAL = 1;
    static final int DEPTH = 2;

    static final int START = 0;
    static final int CENTER = 1;
    static final int END = 2;
    static final int STRETCH = 3;
    static final int BETWEEN = 4;
    static final int UNSET = -1;

    private static final float SPRING = 20f;
    private static final float FADE_WAIT = 0.2f;
    private static final PathInterpolator FADE = new PathInterpolator(0.2f, 0f, 0f, 1f);

    int axis = VERTICAL;
    int gap;
    int align = STRETCH;
    int justify = START;

    private ValueAnimator morphing;
    private int morphFrom;
    private float morphShare = 1f;
    private int morphNatural;
    Sheet sheet;

    Flex(Context context) {
        super(context);
        setClipToPadding(false);
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        return sheet != null && sheet.intercept(event);
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (sheet != null) {
            return sheet.touch(event);
        }
        return super.onTouchEvent(event);
    }

    /**
     * Springs this container from the height it has now to the height its next layout gives it,
     * over `ms` milliseconds, as the Claude app's composer does: a critically damped spring of
     * stiffness 400, held to its bottom edge so it opens upward. A field among its children
     * waits a moment, then fades in at its new place; the rest stays as it is.
     */
    void morph(long ms) {
        if (getHeight() == 0) {
            return;
        }
        if (morphing != null) {
            morphing.cancel();
        }
        morphFrom = getHeight();
        morphShare = 0f;
        setClipToOutline(true);
        fadeFields(0f);
        ValueAnimator animator = ValueAnimator.ofFloat(0f, 1f);
        animator.setDuration(ms);
        animator.setInterpolator(new LinearInterpolator());
        float tail = spring(SPRING * ms / 1000f);
        animator.addUpdateListener(
                a -> {
                    float time = a.getAnimatedFraction();
                    float wt = SPRING * time * ms / 1000f;
                    morphShare = 1f - Math.max(0f, Math.min(1f, (spring(wt) - tail) / (1f - tail)));
                    float wait = Math.max(0f, Math.min(1f, (time - FADE_WAIT) / (1f - FADE_WAIT)));
                    fadeFields(FADE.getInterpolation(wait));
                    requestLayout();
                });
        animator.addListener(
                new android.animation.AnimatorListenerAdapter() {
                    @Override
                    public void onAnimationEnd(android.animation.Animator a) {
                        if (morphing != a) {
                            return;
                        }
                        morphing = null;
                        morphShare = 1f;
                        fadeFields(1f);
                        setClipToOutline(false);
                        requestLayout();
                    }
                });
        morphing = animator;
        animator.start();
    }

    private static float spring(float wt) {
        return (1f + wt) * (float) Math.exp(-wt);
    }

    private void fadeFields(float alpha) {
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child instanceof EditText) {
                child.setAlpha(alpha);
            }
        }
    }

    /** How one child sits in its container. Sizes are pixels. */
    static final class LP extends ViewGroup.LayoutParams {
        static final int FILL = -1;
        static final int WRAP = -2;
        static final int NONE = Integer.MIN_VALUE;

        float grow;
        int alignSelf = UNSET;
        boolean absolute;
        int top = NONE;
        int left = NONE;
        int right = NONE;
        int bottom = NONE;
        int minWidth;
        int minHeight;
        int maxWidth = Integer.MAX_VALUE;
        int maxHeight = Integer.MAX_VALUE;

        LP() {
            super(WRAP, WRAP);
        }
    }

    @Override
    protected LayoutParams generateDefaultLayoutParams() {
        return new LP();
    }

    @Override
    protected boolean checkLayoutParams(LayoutParams p) {
        return p instanceof LP;
    }

    @Override
    protected LayoutParams generateLayoutParams(LayoutParams p) {
        return new LP();
    }

    private static LP lp(View child) {
        LayoutParams p = child.getLayoutParams();
        return p instanceof LP ? (LP) p : new LP();
    }

    private int alignOf(LP p) {
        return p.alignSelf == UNSET ? align : p.alignSelf;
    }

    private static int clamp(int size, int min, int max) {
        return Math.max(min, Math.min(max, size));
    }

    private static int spec(int want, int avail, boolean bounded, int max) {
        if (want >= 0) {
            return MeasureSpec.makeMeasureSpec(Math.min(want, max), MeasureSpec.EXACTLY);
        }
        if (!bounded) {
            return max == Integer.MAX_VALUE
                    ? MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED)
                    : MeasureSpec.makeMeasureSpec(max, MeasureSpec.AT_MOST);
        }
        int room = Math.max(0, Math.min(avail, max));
        return MeasureSpec.makeMeasureSpec(
                room, want == LP.FILL ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST);
    }

    private static int exact(int size) {
        return MeasureSpec.makeMeasureSpec(Math.max(0, size), MeasureSpec.EXACTLY);
    }

    private void measureOne(View child, LP p, int wSpec, int hSpec) {
        child.measure(wSpec, hSpec);
        int w = clamp(child.getMeasuredWidth(), p.minWidth, p.maxWidth);
        int h = clamp(child.getMeasuredHeight(), p.minHeight, p.maxHeight);
        if (w != child.getMeasuredWidth() || h != child.getMeasuredHeight()) {
            child.measure(exact(w), exact(h));
        }
    }

    @Override
    protected void onMeasure(int widthSpec, int heightSpec) {
        int padW = getPaddingLeft() + getPaddingRight();
        int padH = getPaddingTop() + getPaddingBottom();
        boolean wBounded = MeasureSpec.getMode(widthSpec) != MeasureSpec.UNSPECIFIED;
        boolean hBounded = MeasureSpec.getMode(heightSpec) != MeasureSpec.UNSPECIFIED;
        int availW = Math.max(0, MeasureSpec.getSize(widthSpec) - padW);
        int availH = Math.max(0, MeasureSpec.getSize(heightSpec) - padH);
        int contentW = 0;
        int contentH = 0;
        int count = getChildCount();

        if (axis == DEPTH) {
            for (int i = 0; i < count; i++) {
                View child = getChildAt(i);
                LP p = lp(child);
                if (child.getVisibility() == GONE || p.absolute) {
                    continue;
                }
                int w = p.width == LP.WRAP && alignOf(p) == STRETCH ? LP.FILL : p.width;
                int h = p.height == LP.WRAP && justify == STRETCH ? LP.FILL : p.height;
                measureOne(
                        child,
                        p,
                        spec(w, availW, wBounded, p.maxWidth),
                        spec(h, availH, hBounded, p.maxHeight));
                contentW = Math.max(contentW, child.getMeasuredWidth());
                contentH = Math.max(contentH, child.getMeasuredHeight());
            }
        } else {
            boolean vertical = axis == VERTICAL;
            boolean mainBounded = vertical ? hBounded : wBounded;
            boolean crossBounded = vertical ? wBounded : hBounded;
            int availMain = vertical ? availH : availW;
            int availCross = vertical ? availW : availH;
            int used = 0;
            int shown = 0;
            float weights = 0;
            for (int i = 0; i < count; i++) {
                View child = getChildAt(i);
                LP p = lp(child);
                if (child.getVisibility() == GONE || p.absolute) {
                    continue;
                }
                shown++;
                int mainWant = vertical ? p.height : p.width;
                if ((p.grow > 0 || mainWant == LP.FILL) && mainBounded) {
                    weights += p.grow > 0 ? p.grow : 1;
                    continue;
                }
                int crossWant = vertical ? p.width : p.height;
                int crossMax = vertical ? p.maxWidth : p.maxHeight;
                int mainMax = vertical ? p.maxHeight : p.maxWidth;
                int mainSpec =
                        spec(
                                mainWant == LP.FILL ? LP.WRAP : mainWant,
                                availMain - used,
                                mainBounded,
                                mainMax);
                int crossSpec = spec(crossWant, availCross, crossBounded, crossMax);
                if (vertical) {
                    measureOne(child, p, crossSpec, mainSpec);
                    used += child.getMeasuredHeight();
                } else {
                    measureOne(child, p, mainSpec, crossSpec);
                    used += child.getMeasuredWidth();
                }
            }
            used += shown > 1 ? gap * (shown - 1) : 0;
            int spare = Math.max(0, availMain - used);
            for (int i = 0; i < count && weights > 0; i++) {
                View child = getChildAt(i);
                LP p = lp(child);
                int mainWant = vertical ? p.height : p.width;
                if (child.getVisibility() == GONE
                        || p.absolute
                        || !(p.grow > 0 || mainWant == LP.FILL)) {
                    continue;
                }
                float weight = p.grow > 0 ? p.grow : 1;
                int share = Math.round(spare * weight / weights);
                spare -= share;
                weights -= weight;
                int crossWant = vertical ? p.width : p.height;
                int crossMax = vertical ? p.maxWidth : p.maxHeight;
                int crossSpec = spec(crossWant, availCross, crossBounded, crossMax);
                if (vertical) {
                    measureOne(child, p, crossSpec, exact(share));
                    used += child.getMeasuredHeight();
                } else {
                    measureOne(child, p, exact(share), crossSpec);
                    used += child.getMeasuredWidth();
                }
            }
            int cross = 0;
            for (int i = 0; i < count; i++) {
                View child = getChildAt(i);
                if (child.getVisibility() == GONE || lp(child).absolute) {
                    continue;
                }
                cross =
                        Math.max(
                                cross,
                                vertical ? child.getMeasuredWidth() : child.getMeasuredHeight());
            }
            int crossMode = MeasureSpec.getMode(vertical ? widthSpec : heightSpec);
            int crossSize = crossMode == MeasureSpec.EXACTLY ? availCross : cross;
            for (int i = 0; i < count; i++) {
                View child = getChildAt(i);
                LP p = lp(child);
                if (child.getVisibility() == GONE || p.absolute || alignOf(p) != STRETCH) {
                    continue;
                }
                int crossWant = vertical ? p.width : p.height;
                if (crossWant >= 0) {
                    continue;
                }
                int have = vertical ? child.getMeasuredWidth() : child.getMeasuredHeight();
                int target = Math.min(crossSize, vertical ? p.maxWidth : p.maxHeight);
                if (have == target) {
                    continue;
                }
                if (vertical) {
                    measureOne(child, p, exact(target), exact(child.getMeasuredHeight()));
                } else {
                    measureOne(child, p, exact(child.getMeasuredWidth()), exact(target));
                }
                cross = Math.max(cross, target);
            }
            contentW = vertical ? cross : used;
            contentH = vertical ? used : cross;
        }

        int width = resolveSize(Math.max(contentW + padW, getSuggestedMinimumWidth()), widthSpec);
        int height =
                resolveSize(Math.max(contentH + padH, getSuggestedMinimumHeight()), heightSpec);
        morphNatural = height;
        if (morphShare < 1f) {
            height = Math.round(morphFrom + (height - morphFrom) * morphShare);
        }
        setMeasuredDimension(width, height);

        for (int i = 0; i < count; i++) {
            View child = getChildAt(i);
            LP p = lp(child);
            if (child.getVisibility() == GONE || !p.absolute) {
                continue;
            }
            int w =
                    p.left != LP.NONE && p.right != LP.NONE
                            ? exact(width - p.left - p.right)
                            : spec(p.width, width, true, p.maxWidth);
            int h =
                    p.top != LP.NONE && p.bottom != LP.NONE
                            ? exact(height - p.top - p.bottom)
                            : spec(p.height, height, true, p.maxHeight);
            measureOne(child, p, w, h);
        }
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int width = r - l;
        int height = morphShare < 1f ? morphNatural : b - t;
        int left = getPaddingLeft();
        int top = getPaddingTop() + (b - t) - height;
        int innerW = width - left - getPaddingRight();
        int innerH = height - top - getPaddingBottom();
        int count = getChildCount();

        for (int i = 0; i < count; i++) {
            View child = getChildAt(i);
            LP p = lp(child);
            if (child.getVisibility() == GONE || !p.absolute) {
                continue;
            }
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            int x = p.left != LP.NONE ? p.left : p.right != LP.NONE ? width - p.right - cw : 0;
            int y = p.top != LP.NONE ? p.top : p.bottom != LP.NONE ? height - p.bottom - ch : 0;
            child.layout(x, y, x + cw, y + ch);
        }

        if (axis == DEPTH) {
            for (int i = 0; i < count; i++) {
                View child = getChildAt(i);
                LP p = lp(child);
                if (child.getVisibility() == GONE || p.absolute) {
                    continue;
                }
                int cw = child.getMeasuredWidth();
                int ch = child.getMeasuredHeight();
                int x = left + offset(alignOf(p), innerW - cw);
                int y = top + offset(justify, innerH - ch);
                child.layout(x, y, x + cw, y + ch);
            }
            return;
        }

        boolean vertical = axis == VERTICAL;
        int used = 0;
        int shown = 0;
        for (int i = 0; i < count; i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE || lp(child).absolute) {
                continue;
            }
            shown++;
            used += vertical ? child.getMeasuredHeight() : child.getMeasuredWidth();
        }
        int inner = vertical ? innerH : innerW;
        int free = inner - used - (shown > 1 ? gap * (shown - 1) : 0);
        int pos = 0;
        int between = gap;
        if (justify == CENTER) {
            pos = free / 2;
        } else if (justify == END) {
            pos = free;
        } else if (justify == BETWEEN && shown > 1) {
            between = gap + Math.max(0, free) / (shown - 1);
        }
        for (int i = 0; i < count; i++) {
            View child = getChildAt(i);
            LP p = lp(child);
            if (child.getVisibility() == GONE || p.absolute) {
                continue;
            }
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            if (vertical) {
                int x = left + offset(alignOf(p), innerW - cw);
                int y = top + pos;
                child.layout(x, y, x + cw, y + ch);
                pos += ch + between;
            } else {
                int x = left + pos;
                int y = top + offset(alignOf(p), innerH - ch);
                child.layout(x, y, x + cw, y + ch);
                pos += cw + between;
            }
        }
    }

    private static int offset(int align, int free) {
        if (align == CENTER) {
            return free / 2;
        }
        if (align == END) {
            return free;
        }
        return 0;
    }
}
