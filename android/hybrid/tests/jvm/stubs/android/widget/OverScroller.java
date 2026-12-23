package android.widget;

import android.content.Context;

// Give the canvas a deterministic projected endpoint, independent of the device's friction.
public class OverScroller {
    private int x, y;

    public OverScroller(Context context) {}

    public void fling(int startX, int startY, int vx, int vy, int minX, int maxX, int minY, int maxY) {
        x = Math.max(minX, Math.min(maxX, startX + vx / 4));
        y = Math.max(minY, Math.min(maxY, startY + vy / 4));
    }

    public void startScroll(int startX, int startY, int dx, int dy) {
        x = startX + dx;
        y = startY + dy;
    }

    // One posted frame advances to the deterministic endpoint.
    public boolean computeScrollOffset() { return true; }
    public int getCurrX() { return x; }
    public int getCurrY() { return y; }
    public float getCurrVelocity() { return 0; }
    public boolean isFinished() { return true; }
    public void abortAnimation() {}
    public void forceFinished(boolean finished) {}
    public int getFinalX() { return x; }
    public int getFinalY() { return y; }
}
