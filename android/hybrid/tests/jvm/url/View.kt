package android.view

class Window {
    val decorView = View()
}

class View {
    val played = mutableListOf<Int>()
    fun performHapticFeedback(constant: Int) = played.add(constant)
}
