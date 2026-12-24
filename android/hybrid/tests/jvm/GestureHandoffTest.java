package exact.android;

import android.content.Context;
import android.view.MotionEvent;
import android.view.View;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import kotlin.Unit;
import static android.view.MotionEvent.*;

// Run the full controller with a recording boundary in place of JNI.
public final class GestureHandoffTest {
    private static Field field(String name) throws ReflectiveOperationException {
        Field field = GestureController.class.getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    @SuppressWarnings("unchecked")
    private static GestureController begin() throws ReflectiveOperationException {
        View view = new View(new Context());
        view.setSizeForTest(400, 700);
        var controller = new GestureController(view, new SceneState(), 1f, 16f,
                (id, kind, data) -> Unit.INSTANCE, (node, scroll) -> Unit.INSTANCE, () -> Unit.INSTANCE);
        field("handle").setLong(controller, 1L);
        var bindings = (Map<Integer, MotionBinding>) field("registrations").get(controller);
        bindings.put(1, new MotionBinding(1, "", 12, 1, List.of(), 0));
        var bounds = (Map<Integer, float[]>) field("handoffBounds").get(controller);
        bounds.put(1, new float[]{0f, 100f});
        Native.received.clear();
        send(controller, ACTION_DOWN, 7, 20, -1, 0);
        send(controller, ACTION_POINTER_DOWN | (1 << 8), 7, 20, 11, 90);
        return controller;
    }

    private static void send(GestureController controller, int action, int id, int y, int other, int otherY) {
        MotionEvent event = MotionEvent.obtain(1L, 20L, action, id, y, 0);
        event.setPointerIdForTest(id);
        event.setSecondForTest(other, other, otherY);
        if (action == ACTION_DOWN) controller.rememberTouchOrigin$main(event);
        controller.onTouchEvent(event, new int[]{1}, 3);
        event.recycle();
    }

    private static void expect(String... samples) {
        if (!Native.received.equals(List.of(samples))) {
            throw new AssertionError("handoff owner expected " + List.of(samples) + ", got " + Native.received);
        }
    }

    public static void main(String[] args) throws ReflectiveOperationException {
        var c = begin();
        // The owner moved to index 1. Lifting it must finish the sheet exactly once.
        send(c, ACTION_MOVE, 11, 91, 7, 48);
        send(c, ACTION_POINTER_UP | (1 << 8), 11, 92, 7, 50);
        send(c, ACTION_MOVE, 11, 122, -1, 0);
        send(c, ACTION_UP, 11, 124, -1, 0);
        expect("7:0:20", "7:1:48", "7:2:50");

        c = begin();
        send(c, ACTION_POINTER_UP | (1 << 8), 7, 20, 11, 90);
        send(c, ACTION_MOVE, 7, 25, -1, 0);
        send(c, ACTION_UP, 7, 25, -1, 0);
        expect("7:0:20", "7:1:25", "7:3:25");

        c = begin();
        send(c, ACTION_MOVE, 7, 5, 11, 90);
        send(c, ACTION_POINTER_UP, 7, 4, 11, 91);
        send(c, ACTION_MOVE, 11, 120, -1, 0);
        send(c, ACTION_UP, 11, 122, -1, 0);
        expect("7:0:20", "7:3:5");
        c = begin();
        send(c, ACTION_MOVE, 11, 121, -1, 0);
        send(c, ACTION_UP, 11, 122, -1, 0);
        expect("7:0:20", "7:3:0");
        CanvasContactTest.full();
        CanvasHandoffTest.run();
        System.out.println("GestureHandoffTest passed");
    }
}

final class Native {
    static final List<String> received = new ArrayList<>();

    static long gestureCreate(double touchSlop) { return 1L; }
    static final java.util.Set<Long> handoff = new java.util.HashSet<>();
    static void gestureDetachNode(long handle, long id) {
        handoff.remove(id);
    }
    static int gestureRegisterDsl(long handle, long id, String spec, boolean height) {
        if (spec.contains("scroll=handoff")) handoff.add(id);
        else handoff.remove(id);
        return 1;
    }
    static boolean gestureSyncReorder(long handle, byte[] data, double now) { return false; }

    static boolean gestureHandoffBounds(long handle, long id, double[] bounds) {
        if (!handoff.contains(id)) return false;
        bounds[1] = 100;
        return true;
    }

    static double[] style;
    static boolean gestureSetBoxStyle(long handle, long id, int prop, double x, double y, double z,
            double w, double width, double height, int curve, double duration, double delay,
            double p1, double p2, double p3, double p4, double now) {
        if (prop == 0 && (width != 200 || height != 80)) throw new AssertionError("wrong translation box");
        if (prop != 1) received.add(prop + ":" + curve + ":" + x);
        return true;
    }
    static int gestureAdvance(long handle, double now) { return 0; }
    static boolean gestureReorderAutoscroll(long handle, double[] sample) { return false; }

    static boolean gestureSampleTransform(long handle, long id, double now, double[] sample) {
        if (style != null) {
            System.arraycopy(style, 0, sample, 0, style.length);
            return style[4] != 0;
        }
        sample[2] = sample[4] = 1;
        sample[5] = Double.NaN;
        return false;
    }

    static int gestureStepPointer(long handle, int id, int phase, double x, double y,
            double time, double leading, double trailing, long[] hits) {
        received.add(id + ":" + phase + ":" + (int) y);
        return 0;
    }

    static double gestureNextDeadline(long handle) { return -1; }
    static int[] gestureTakeHaptics(long handle) { return null; }
    static String[] gestureTakeCommits(long handle) { return null; }
    static boolean gestureReorderLifted(long handle, double time, long[] nodes, double[] values) { return false; }
    static double[] gestureReorderSiblingOffsets(long handle, double time) { return null; }
}
