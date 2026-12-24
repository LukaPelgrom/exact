package android.view;

public final class Choreographer {
    public interface FrameCallback {
        void doFrame(long nanos);
    }

    public static Choreographer getInstance() { return new Choreographer(); }
    private static FrameCallback pending;
    public void postFrameCallback(FrameCallback callback) { pending = callback; }
    public void removeFrameCallback(FrameCallback callback) {
        if (pending == callback) pending = null;
    }
    public static void tick() {
        var frame = pending;
        pending = null;
        frame.doFrame(0);
    }
}
