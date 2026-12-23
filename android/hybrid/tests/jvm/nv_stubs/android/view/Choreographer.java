package android.view;

public final class Choreographer {
    public interface FrameCallback {
        void doFrame(long nanos);
    }

    public static Choreographer getInstance() { return new Choreographer(); }
    public void postFrameCallback(FrameCallback callback) {}
    public void removeFrameCallback(FrameCallback callback) {}
}
