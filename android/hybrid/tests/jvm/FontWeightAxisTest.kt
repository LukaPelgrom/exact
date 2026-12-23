package exact.android

import exact.android.ExactFontRegistry.FontAsset

internal object FontWeightAxisTest {
    fun run() {
        val path = "app_assets/fonts/Variable.ttf"
        val full = FontAsset(path, 100, 900)
        val families = mapOf(
            "Full" to full,
            "Limited" to FontAsset(path, 400, 700),
            "Static" to FontAsset("app_assets/fonts/Regular.ttf"),
        )
        fun select(vararg members: String) = ExactFontRegistry.resolveStackAssetPathWith(
            members = members.toList(),
            lookupAsset = families::get,
            isInstalled = { it == "Roboto" },
        )
        requireHybridEquals(null, select("sans-serif", "Full"), "generic before bundled")
        requireHybridEquals(null, select("Roboto", "Full"), "installed before bundled")
        requireHybridEquals(full, select("Missing", "Full", "sans-serif"), "missing family falls through")
        requireHybridEquals(full, select("Full", "sans-serif"), "bundled before generic")

        fun axis(family: String, weight: Int) = checkNotNull(select(family)).weightAxisFor(weight)
        requireHybridEquals("'wght' 900", axis("Full", 900), "full range of a shared file")
        requireHybridEquals("'wght' 700", axis("Limited", 900), "upper limit of the selected family")
        requireHybridEquals("'wght' 400", axis("Limited", 100), "lower limit of the selected family")
        requireHybridEquals("'wght' 525", axis("Limited", 525), "intermediate weight")
        requireHybridEquals("'wght' 400", axis("Full", 400), "the file default can differ from 400")
        requireHybridEquals(null, axis("Static", 700), "a face of one weight has no axis to set")

        val limited = checkNotNull(select("Limited"))
        requireHybridEquals("'wght' 400", full.glyphAxes(400, ""), "regular glyphs use the measured weight")
        requireHybridEquals("'wght' 700", limited.glyphAxes(900, ""), "glyphs use the same upper limit")
        val shaped = "'wght' 525,'opsz' 14"
        requireHybridEquals(shaped, limited.glyphAxes(700, shaped), "preserve the shaper's axes")
    }
}
