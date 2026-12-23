package android.widget;

import android.content.Context;

public final class EdgeEffect {
    private final Context context;

    public EdgeEffect(Context context) { this.context = context; }
    public void onPull(float distance) { context.edgePulls++; }
    public void onRelease() { context.edgeReleases++; }
    public boolean isFinished() { return true; }
}
