package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.ColorFilter;

public abstract class Drawable {
    private ColorFilter filter;

    public abstract void draw(Canvas canvas);
    public abstract void setAlpha(int alpha);
    public abstract void setColorFilter(ColorFilter filter);
    public abstract int getOpacity();
    public ColorFilter getColorFilter() { return filter; }
    public Drawable mutate() { return this; }
}
