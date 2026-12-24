package android.util;

public class SparseArray<E> {
    private final java.util.HashMap<Integer, E> items = new java.util.HashMap<>();
    public E get(int key) { return items.get(key); }
    public void put(int key, E value) { items.put(key, value); }
    public void remove(int key) { items.remove(key); }
}
