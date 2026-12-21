package exact.android

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

/**
 * Native Material 3 Top App Bar rendered from engine-authoritative `Chrome` and `ChromeItem`
 * rows (`CHRM` tail). Applies edge-to-edge status-bar top padding, bounded Material ripples,
 * HWUI vector symbol glyphs, and native TalkBack / resource-id accessibility metadata.
 */
internal class ExactTopAppBar(
    context: Context,
    private val themeState: ExactThemeState,
    private val onPressItem: (Long, Int, Int) -> Unit,
    private val onNavigateBack: () -> Unit,
) : FrameLayout(context) {
    private val density = resources.displayMetrics.density
    private val symbols = ExactSymbolRenderer()
    private val anchors = HashMap<Int, View>(8)

    private val barRow = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private val leadingGroup = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private val titleColumn = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private val titleView = TextView(context).apply {
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
        includeFontPadding = false
    }
    private val subtitleView = TextView(context).apply {
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        includeFontPadding = false
        visibility = GONE
    }
    private val trailingGroup = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    private val divider = View(context).apply {
        visibility = GONE
    }

    private var lastBar: ChromeBarState? = null
    private var lastDark: Boolean = false
    private var lastTopInsetPx: Int = -1
    private var lastScrolled: Boolean = false
    private var currentRevision: Long = 0L

    init {
        visibility = GONE
        isClickable = false
        isFocusable = false
        clipChildren = false
        clipToPadding = false

        titleColumn.addView(
            titleView,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )
        titleColumn.addView(
            subtitleView,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )

        barRow.addView(
            leadingGroup,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.MATCH_PARENT,
            ),
        )
        barRow.addView(
            titleColumn,
            LinearLayout.LayoutParams(
                0,
                LinearLayout.LayoutParams.MATCH_PARENT,
                1f,
            ),
        )
        barRow.addView(
            trailingGroup,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.MATCH_PARENT,
            ),
        )

        addView(
            barRow,
            LayoutParams(
                LayoutParams.MATCH_PARENT,
                dp(56f),
            ),
        )
        addView(
            divider,
            LayoutParams(
                LayoutParams.MATCH_PARENT,
                dp(0.5f).coerceAtLeast(1),
                Gravity.BOTTOM,
            ),
        )
    }

    internal fun anchorViewFor(nodeId: Int): View? = anchors[nodeId]

    fun sync(scene: SceneState, topInsetDp: Float, dark: Boolean) {
        currentRevision = scene.revision
        val bar = scene.activeChromeBar()
        if (bar == null) {
            if (visibility != GONE) {
                visibility = GONE
                anchors.clear()
                lastBar = null
            }
            return
        }
        val topInsetPx = (topInsetDp.coerceAtLeast(0f) * density).roundToInt()
        val scrollY = if (bar.scrollNodeId != 0) {
            scene.nodes[bar.scrollNodeId]?.let { scene.shownScrollY(it) } ?: 0f
        } else {
            0f
        }
        val scrolled = scrollY > 2f

        if (visibility != VISIBLE) visibility = VISIBLE
        if (topInsetPx != lastTopInsetPx) {
            lastTopInsetPx = topInsetPx
            setPadding(0, topInsetPx, 0, 0)
        }

        val structureChanged = bar != lastBar || dark != lastDark
        if (structureChanged) {
            lastBar = bar
            lastDark = dark
            bindBar(bar, dark)
        }
        if (structureChanged || scrolled != lastScrolled) {
            lastScrolled = scrolled
            applySurfaceStyle(dark, scrolled)
        }
    }

    fun onScrollChanged(scene: SceneState, dark: Boolean) {
        val bar = lastBar ?: return
        if (visibility != VISIBLE) return
        val scrollY = if (bar.scrollNodeId != 0) {
            scene.nodes[bar.scrollNodeId]?.let { scene.shownScrollY(it) } ?: 0f
        } else {
            0f
        }
        val scrolled = scrollY > 2f
        if (scrolled != lastScrolled) {
            lastScrolled = scrolled
            applySurfaceStyle(dark, scrolled)
        }
    }

    private fun applySurfaceStyle(dark: Boolean, scrolled: Boolean) {
        if (scrolled) {
            val base = themeState.sheetSurfaceArgb(dark)
            val tinted = (base and 0x00FFFFFF) or (0xF2 shl 24)
            setBackgroundColor(tinted)
            divider.setBackgroundColor(if (dark) 0x24FFFFFF else 0x1A000000)
            divider.visibility = VISIBLE
        } else {
            setBackgroundColor(Color.TRANSPARENT)
            divider.visibility = GONE
        }
    }

    private fun bindBar(bar: ChromeBarState, dark: Boolean) {
        val onSurface = themeState.onSurfaceArgb(dark)
        val onSurfaceVariant = withAlpha(onSurface, if (dark) 0xB3 else 0x99)
        val rippleColor = if (dark) 0x33FFFFFF else 0x22000000
        val accent = 0xFF0A84FF.toInt()

        anchors.clear()
        leadingGroup.removeAllViews()
        trailingGroup.removeAllViews()

        leadingGroup.setPadding(dp(4f), 0, 0, 0)
        trailingGroup.setPadding(0, 0, dp(4f), 0)

        for (item in bar.leading) {
            val btn = buildItemView(item, isLeading = true, dark = dark, onSurface = onSurface, rippleColor = rippleColor, accent = accent)
            leadingGroup.addView(btn)
            if (item.nodeId != 0) anchors[item.nodeId] = btn
        }
        for (item in bar.trailing) {
            val btn = buildItemView(item, isLeading = false, dark = dark, onSurface = onSurface, rippleColor = rippleColor, accent = accent)
            trailingGroup.addView(btn)
            if (item.nodeId != 0) anchors[item.nodeId] = btn
        }

        val startPad = if (bar.leading.isEmpty()) dp(16f) else dp(4f)
        val endPad = if (bar.trailing.isEmpty()) dp(16f) else dp(4f)
        titleColumn.setPadding(startPad, 0, endPad, 0)

        val centered = bar.titleAlign == 2
        val gravity = if (centered) Gravity.CENTER_HORIZONTAL else Gravity.START
        titleView.gravity = gravity
        subtitleView.gravity = gravity

        titleView.text = bar.title
        titleView.setTextColor(onSurface)
        titleView.typeface = when {
            bar.titleWeight >= 700 -> Typeface.create("sans-serif-medium", Typeface.BOLD)
            else -> Typeface.create("sans-serif-medium", Typeface.NORMAL)
        }
        titleView.visibility = if (bar.title.isEmpty()) GONE else VISIBLE
        applyTestIdDelegate(titleView, bar.titleTestId, "android.widget.TextView", bar.title, enabled = true)

        if (bar.subtitle.isNotEmpty()) {
            subtitleView.text = bar.subtitle
            subtitleView.setTextColor(onSurfaceVariant)
            subtitleView.visibility = VISIBLE
            applyTestIdDelegate(subtitleView, bar.subtitleTestId, "android.widget.TextView", bar.subtitle, enabled = true)
        } else {
            subtitleView.visibility = GONE
        }
    }

    private fun buildItemView(
        item: ChromeItemState,
        isLeading: Boolean,
        dark: Boolean,
        onSurface: Int,
        rippleColor: Int,
        accent: Int,
    ): View {
        val defaultTint = if (item.hasTint && (item.tintArgb ushr 24) != 0) item.tintArgb else onSurface
        val effectiveTint = if (item.disabled) withAlpha(defaultTint, 0x61) else defaultTint
        val desc = item.label.ifEmpty { item.title }

        val view: View = when {
            item.iconVec.isNotEmpty() -> {
                val iconBtn = SymbolActionView(
                    context = context,
                    symbols = symbols,
                    spec = item.iconVec,
                    tint = if (item.prominent && !item.disabled) Color.WHITE else effectiveTint,
                    fillColor = if (item.prominent) (if (item.disabled) withAlpha(accent, 0x61) else accent) else 0,
                    iconSizePx = dp(22f).toFloat(),
                )
                iconBtn.layoutParams = LinearLayout.LayoutParams(dp(48f), dp(48f))
                val mask = GradientDrawable().apply {
                    shape = GradientDrawable.OVAL
                    setColor(Color.WHITE)
                }
                iconBtn.background = RippleDrawable(ColorStateList.valueOf(rippleColor), null, mask)
                iconBtn
            }
            isLeading && item.title.length in 1..2 -> {
                val badge = FrameLayout(context)
                badge.layoutParams = LinearLayout.LayoutParams(dp(48f), dp(48f))
                val circle = TextView(context).apply {
                    text = item.title
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                    typeface = Typeface.create("sans-serif-medium", Typeface.BOLD)
                    setTextColor(effectiveTint)
                    gravity = Gravity.CENTER
                    background = GradientDrawable().apply {
                        shape = GradientDrawable.OVAL
                        setColor(if (dark) 0x26FFFFFF else 0x16000000)
                    }
                }
                badge.addView(circle, LayoutParams(dp(34f), dp(34f), Gravity.CENTER))
                val mask = GradientDrawable().apply {
                    shape = GradientDrawable.OVAL
                    setColor(Color.WHITE)
                }
                badge.background = RippleDrawable(ColorStateList.valueOf(rippleColor), null, mask)
                badge
            }
            else -> {
                val pill = TextView(context).apply {
                    text = item.title.ifEmpty { desc }
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                    typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
                    gravity = Gravity.CENTER
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                }
                if (item.prominent) {
                    pill.setTextColor(if (item.disabled) withAlpha(Color.WHITE, 0x80) else Color.WHITE)
                    pill.setPadding(dp(14f), 0, dp(14f), 0)
                    val bg = GradientDrawable().apply {
                        shape = GradientDrawable.RECTANGLE
                        cornerRadius = dp(18f).toFloat()
                        setColor(if (item.disabled) withAlpha(accent, 0x61) else accent)
                    }
                    pill.background = RippleDrawable(ColorStateList.valueOf(rippleColor), bg, null)
                    pill.layoutParams = LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.WRAP_CONTENT,
                        dp(36f),
                    ).apply {
                        marginStart = dp(4f)
                        marginEnd = dp(8f)
                    }
                } else {
                    pill.setTextColor(effectiveTint)
                    pill.setPadding(dp(12f), 0, dp(12f), 0)
                    val mask = GradientDrawable().apply {
                        shape = GradientDrawable.RECTANGLE
                        cornerRadius = dp(20f).toFloat()
                        setColor(Color.WHITE)
                    }
                    pill.background = RippleDrawable(ColorStateList.valueOf(rippleColor), null, mask)
                    pill.layoutParams = LinearLayout.LayoutParams(
                        LinearLayout.LayoutParams.WRAP_CONTENT,
                        dp(48f),
                    )
                }
                pill
            }
        }

        view.isEnabled = !item.disabled
        view.isClickable = !item.disabled
        view.isFocusable = true
        view.contentDescription = desc
        applyTestIdDelegate(view, item.testId, "android.widget.Button", desc, enabled = !item.disabled)
        if (!item.disabled) {
            view.setOnClickListener {
                if (item.nodeId != 0) {
                    onPressItem(currentRevision, item.nodeId, item.generation)
                } else if (item.isBack) {
                    onNavigateBack()
                }
            }
        }
        return view
    }

    private fun applyTestIdDelegate(
        view: View,
        testId: String,
        className: String,
        label: String,
        enabled: Boolean,
    ) {
        view.accessibilityDelegate = object : AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = className
                info.isEnabled = enabled
                if (label.isNotEmpty() && info.text.isNullOrEmpty()) {
                    info.contentDescription = label
                }
                if (testId.isNotEmpty()) {
                    info.viewIdResourceName = "${host.context.packageName}:id/$testId"
                }
            }
        }
    }

    private fun dp(value: Float): Int = (value * density).roundToInt()

    private fun withAlpha(argb: Int, alpha: Int): Int =
        (argb and 0x00FFFFFF) or ((alpha and 0xFF) shl 24)

    private class SymbolActionView(
        context: Context,
        private val symbols: ExactSymbolRenderer,
        private val spec: String,
        private val tint: Int,
        private val fillColor: Int,
        private val iconSizePx: Float,
    ) : View(context) {
        private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
            color = fillColor
        }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val cx = width * 0.5f
            val cy = height * 0.5f
            if ((fillColor ushr 24) != 0) {
                val radius = (minOf(width, height) * 0.38f)
                canvas.drawCircle(cx, cy, radius, fillPaint)
            }
            val saved = canvas.save()
            canvas.translate(cx - iconSizePx * 0.5f, cy - iconSizePx * 0.5f)
            symbols.draw(canvas, spec, tint, iconSizePx, iconSizePx)
            canvas.restoreToCount(saved)
        }
    }
}
