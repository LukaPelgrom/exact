package android.view;

public interface WindowManager {
    final class LayoutParams {
        public int flags;
        public int softInputMode;
        private int fitInsetsTypes = 7;

        public int getFitInsetsTypes() { return fitInsetsTypes; }
        public void setFitInsetsTypes(int types) { fitInsetsTypes = types; }
    }
}
