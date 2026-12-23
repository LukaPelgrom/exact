package android.view;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

// Record the samples presented to Android. The device owns the velocity estimator.
public final class VelocityTracker {
    public record Sample(int action, long time, float x, float y, int pointerId) {}
    public final List<Sample> samples = new ArrayList<>();

    public static VelocityTracker obtain() { return new VelocityTracker(); }

    public void addMovement(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) samples.clear();
        samples.add(new Sample(event.getActionMasked(), event.getEventTime(), event.getX(), event.getY(), event.getPointerId(0)));
    }

    // Tests choose a separate estimate for each finger, independent of Android's friction.
    public static final Map<Integer, Float> yForTest = new HashMap<>();
    public void computeCurrentVelocity(int units) { computeCurrentVelocity(units, Float.MAX_VALUE); }
    public void computeCurrentVelocity(int units, float maximum) {}
    public float getXVelocity() { return 0; }
    public float getYVelocity() { return getYVelocity(samples.get(samples.size() - 1).pointerId()); }
    public float getXVelocity(int id) { return 0; }
    public float getYVelocity(int id) { return yForTest.getOrDefault(id, 0f); }

    public void recycle() { samples.clear(); }
}
