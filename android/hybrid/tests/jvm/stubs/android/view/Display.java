package android.view;

public final class Display {
    public static final class Mode {
        private final int width, height;
        private final float rate;

        public Mode(int width, int height, float rate) {
            this.width = width;
            this.height = height;
            this.rate = rate;
        }

        public int getPhysicalWidth() { return width; }
        public int getPhysicalHeight() { return height; }
        public float getRefreshRate() { return rate; }
    }

    public Mode current;
    public Mode[] modes;

    public Mode getMode() { return current; }
    public Mode[] getSupportedModes() { return modes; }
}
