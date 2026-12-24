package android.view;

public interface WindowManager {
    Display getDefaultDisplay();

    final class LayoutParams {
        public int flags;
        public int softInputMode;
        public float preferredRefreshRate;
        public int preferredDisplayModeId;
        private int fitInsetsTypes = 7;

        public int getFitInsetsTypes() { return fitInsetsTypes; }
        public void setFitInsetsTypes(int types) { fitInsetsTypes = types; }
    }
}
