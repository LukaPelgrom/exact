package android.view;

public final class Window {
    private final Display display = new Display();
    private WindowManager.LayoutParams attributes = new WindowManager.LayoutParams();
    public int updates;

    public WindowManager getWindowManager() { return () -> display; }
    public WindowManager.LayoutParams getAttributes() { return attributes; }

    public void setAttributes(WindowManager.LayoutParams attributes) {
        this.attributes = attributes;
        updates++;
    }
}
