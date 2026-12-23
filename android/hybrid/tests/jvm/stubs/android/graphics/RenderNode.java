package android.graphics;

/** Hands out a software canvas. What it records is dropped. */
public final class RenderNode {
    public RenderNode(String name) {}

    public boolean setPosition(int left, int top, int right, int bottom) {
        return true;
    }

    public RecordingCanvas beginRecording(int width, int height) {
        return new RecordingCanvas();
    }

    public void endRecording() {}

    public boolean setRenderEffect(RenderEffect effect) {
        return true;
    }
}
