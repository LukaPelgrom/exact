package android.widget;

import android.content.Context;
import android.view.MotionEvent;
import android.view.View;

public class EditText extends View {
    public EditText(Context context) { super(context); }
    public boolean canScrollVertically(int direction) { return false; }
    @Override public boolean onTouchEvent(MotionEvent event) { return true; }
}
