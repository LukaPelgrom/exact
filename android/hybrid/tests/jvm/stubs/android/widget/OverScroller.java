package android.widget;

import android.content.Context;

// Give the canvas a deterministic projected endpoint, independent of the device's friction.
public class OverScroller {
    public interface Frames { boolean halfway(); }

    private final Context context;
    private int x, y, atX, atY;

    public OverScroller(Context context) { this.context = context; }

    public void fling(int startX, int startY, int vx, int vy, int minX, int maxX, int minY, int maxY) {
        atX = startX;
        atY = startY;
        x = Math.max(minX, Math.min(maxX, startX + vx / 4));
        y = Math.max(minY, Math.min(maxY, startY + vy / 4));
    }

    public void startScroll(int startX, int startY, int dx, int dy) {
        atX = startX;
        atY = startY;
        x = startX + dx;
        y = startY + dy;
    }

    public boolean computeScrollOffset() {
        if (context instanceof Frames frames && frames.halfway()) {
            atX += (x - atX) / 2;
            atY += (y - atY) / 2;
            return true;
        }
        atX = x;
        atY = y;
        return true;
    }
    public int getCurrX() { return atX; }
    public int getCurrY() { return atY; }
    public float getCurrVelocity() { return 0; }
    public boolean isFinished() { return atX == x && atY == y; }
    public void abortAnimation() { computeScrollOffset(); }
    public void forceFinished(boolean finished) {}
    public int getFinalX() { return x; }
    public int getFinalY() { return y; }
}
