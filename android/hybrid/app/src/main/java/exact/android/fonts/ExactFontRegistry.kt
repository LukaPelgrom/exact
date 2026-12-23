package exact.android

import android.content.res.AssetManager
import android.graphics.Typeface
import android.graphics.fonts.Font
import android.os.Build
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap

/**
 * Session-scoped bundled font loader and custom font-stack resolver for Android (`LLP 1019`, `P9`).
 *
 * Scans `app_assets/fonts` (copied from `<app>/assets/fonts`) and optional `font-stacks.json`
 * (generated at build time from `Plan.stacks`) to map stack ordinals (`>= 8`) and family names
 * to `Typeface` (Tier-1 `TextMeasurer` / `ExactCanvasView`) and `android.graphics.fonts.Font`
 * (Tier-2 `GlyphTextRenderer` / `Tier2Shaper`).
 *
 * Compiled ONLY into APKs with bundled fonts or `font-family` declarations (`has_fonts=1`);
 * non-font APKs link `ExactFontRegistryStub.kt` (zero asset I/O and minimal DEX).
 */
class ExactFontRegistry(private val assets: AssetManager) {
    internal class FontAsset(
        val assetPath: String,
        val weight: Int = 400,
        val weightMax: Int = weight,
        val italic: Boolean = false,
    ) {
        // Even 400 needs an explicit axis when the file defaults to another weight.
        fun weightAxisFor(requested: Int): String? =
            if (weightMax > weight) "'wght' ${requested.coerceIn(weight, weightMax)}" else null

        fun glyphAxes(requested: Int, shaped: String): String = shaped.ifEmpty {
            weightAxisFor(requested) ?: if (requested != 400) "'wght' $requested" else ""
        }
    }

    private val stacks = HashMap<Int, List<String>>()
    // Normalized declared family name -> face records from `plan.faces`
    private val declaredFaces = HashMap<String, List<FontAsset>>()
    private val scannedFonts = LinkedHashMap<String, FontAsset>()
    private val typefaceCache = ConcurrentHashMap<String, Typeface>()
    private val api31FontCache = ConcurrentHashMap<String, Font>()

    init {
        loadFontStacks()
        scanAssetFonts("app_assets")
    }

    private fun loadFontStacks() {
        val text = try {
            assets.open("font-stacks.json").bufferedReader(Charsets.UTF_8).use { it.readText() }
        } catch (_: Throwable) {
            return
        }
        try {
            val root = JSONObject(text)
            val stacksObj = root.optJSONObject("stacks") ?: root
            val keys = stacksObj.keys()
            while (keys.hasNext()) {
                val key = keys.next()
                val stackId = key.toIntOrNull() ?: continue
                val arr = stacksObj.optJSONArray(key) ?: continue
                val members = ArrayList<String>(arr.length())
                for (i in 0 until arr.length()) {
                    val m = arr.optString(i, "").trim()
                    if (m.isNotEmpty()) members.add(m)
                }
                if (members.isNotEmpty()) stacks[stackId] = members
            }
            val facesObj = root.optJSONObject("faces")
            if (facesObj != null) {
                val fKeys = facesObj.keys()
                while (fKeys.hasNext()) {
                    val famName = fKeys.next()
                    val arr = facesObj.optJSONArray(famName) ?: continue
                    val list = ArrayList<FontAsset>(arr.length())
                    for (i in 0 until arr.length()) {
                        val f = arr.optJSONObject(i) ?: continue
                        val rawSource = f.optString("source", "").trim()
                        if (rawSource.isEmpty()) continue
                        val assetPath = if (rawSource.startsWith("assets/")) {
                            "app_assets/" + rawSource.removePrefix("assets/")
                        } else {
                            "app_assets/$rawSource"
                        }
                        val w = f.optInt("weight", 400)
                        val wMax = f.optInt("weightMax", w)
                        val it = f.optBoolean("italic", false)
                        list.add(FontAsset(assetPath, w, wMax, it))
                    }
                    if (list.isNotEmpty()) {
                        declaredFaces[normalize(famName)] = list
                    }
                }
            }
        } catch (_: Throwable) {
        }
    }

    private fun scanAssetFonts(dir: String) {
        val entries = try {
            assets.list(dir)
        } catch (_: Throwable) {
            null
        } ?: return
        for (name in entries.sorted()) {
            if (name.startsWith(".")) continue
            val path = "$dir/$name"
            val lower = name.lowercase()
            if (lower.endsWith(".ttf") || lower.endsWith(".otf")) {
                val stem = name.substring(0, name.lastIndexOf('.'))
                val asset = FontAsset(path)
                registerAssetPath(stem, asset)
                val base = stem.substringBefore('-')
                if (base != stem) registerAssetPath(base, asset)
            } else {
                scanAssetFonts(path)
            }
        }
    }

    private fun registerAssetPath(name: String, asset: FontAsset) {
        val norm = normalize(name)
        if (norm.isNotEmpty() && !scannedFonts.containsKey(norm)) {
            scannedFonts[norm] = asset
        }
    }

    fun assetPathForFamily(familyName: String, weight: Int = 400, italic: Boolean = false): String? =
        assetForFamily(familyName, weight, italic)?.assetPath

    private fun assetForFamily(familyName: String, weight: Int, italic: Boolean): FontAsset? {
        val norm = normalize(familyName)
        if (norm.isEmpty()) return null
        declaredFaces[norm]?.let { faces ->
            val best = faces.minByOrNull { f ->
                val slantPen = if (f.italic == italic) 0 else 1000
                val dist = when {
                    weight in f.weight..f.weightMax -> 0
                    weight < f.weight -> f.weight - weight
                    else -> weight - f.weightMax
                }
                slantPen + dist
            }
            if (best != null) return best
        }
        scannedFonts[norm]?.let { return it }
        // Prefix fallback only for weight/style suffixes (e.g. `customheavyregular`) in deterministic order.
        for ((k, v) in scannedFonts) {
            if (k.startsWith(norm) && isStyleSuffix(k.substring(norm.length))) {
                return v
            }
        }
        return null
    }

    private fun isStyleSuffix(suffix: String): Boolean {
        return suffix in setOf(
            "regular", "bold", "italic", "bolditalic", "medium", "semibold",
            "heavy", "black", "light", "thin", "extralight", "extrabold", "variable",
        )
    }

    fun resolveTypeface(fontFamily: Int, weight: Int, italic: Boolean): Typeface {
        val clamped = weight.coerceIn(100, 900)
        val cacheKey = "$fontFamily:$clamped:$italic"
        typefaceCache[cacheKey]?.let { return it }

        val resolved = when {
            fontFamily >= 8 -> resolveStackTypeface(stacks[fontFamily], clamped, italic)
            fontFamily == 3 || fontFamily == 4 -> createSystem(Typeface.SERIF, clamped, italic)
            fontFamily == 5 || fontFamily == 6 -> createSystem(Typeface.MONOSPACE, clamped, italic)
            else -> createSystem(Typeface.SANS_SERIF, clamped, italic)
        }
        typefaceCache[cacheKey] = resolved
        return resolved
    }

    fun resolveTypefaceByName(familyName: String, weight: Int, italic: Boolean): Typeface? {
        val clamped = weight.coerceIn(100, 900)
        val asset = assetForFamily(familyName, clamped, italic)
        if (asset != null) {
            return loadAssetTypeface(asset, clamped, italic)
        }
        return resolveInstalledTypeface(familyName, clamped, italic)
    }

    /** Resolve an ordered comma-separated or `|`-separated stack key for Tier-2 shaping. */
    fun resolveStackKeyTypeface(stackKey: String, weight: Int, italic: Boolean): Typeface? {
        val rawMembers = stackKey.removePrefix("stack:").substringBefore(':')
        val members = rawMembers.split('|').filter { it.isNotEmpty() }
        if (members.isEmpty()) return null
        return resolveStackTypeface(members, weight.coerceIn(100, 900), italic)
    }

    internal fun resolveStackAssetPath(members: List<String>, weight: Int, italic: Boolean): FontAsset? {
        return resolveStackAssetPathWith(
            members = members,
            lookupAsset = { name -> assetForFamily(name, weight, italic) },
            isInstalled = ::isInstalledSystemFont,
        )
    }

    private fun isInstalledSystemFont(name: String): Boolean {
        return try {
            Typeface.create(name, Typeface.NORMAL) != Typeface.DEFAULT
        } catch (_: Throwable) {
            false
        }
    }

    fun resolveApi31Font(faceKey: String): Font? {
        if (Build.VERSION.SDK_INT < 31) return null
        val queryIdx = faceKey.indexOf('?')
        val axesSpec = if (queryIdx > 0) faceKey.substring(queryIdx + 1) else ""
        val beforeQuery = if (queryIdx > 0) faceKey.substring(0, queryIdx) else faceKey
        val hashIdx = beforeQuery.lastIndexOf('#')
        val ttcIndex = if (hashIdx > 0) beforeQuery.substring(hashIdx + 1).toIntOrNull() ?: 0 else 0
        val baseKey = if (hashIdx > 0) beforeQuery.substring(0, hashIdx) else beforeQuery
        val wantWeight = Regex(":w(\\d+)").find(baseKey)?.groupValues?.get(1)?.toIntOrNull()
            ?: if (baseKey.contains(":bold")) 700 else 400
        val wantItalic = baseKey.contains(":italic")
        val asset = when {
            baseKey.startsWith("asset:") -> FontAsset(baseKey.removePrefix("asset:").substringBefore(':'))
            baseKey.startsWith("family:") -> {
                val rawName = baseKey.removePrefix("family:").substringBefore(':')
                assetForFamily(rawName, wantWeight, wantItalic)
            }
            baseKey.startsWith("stack:") -> {
                val members = baseKey.removePrefix("stack:").substringBefore(':').split('|')
                resolveStackAssetPath(members, wantWeight, wantItalic)
            }
            else -> null
        } ?: return null
        val path = asset.assetPath
        val effectiveAxes = asset.glyphAxes(wantWeight, axesSpec)
        val cacheKey = "$path#$ttcIndex?$effectiveAxes:$wantItalic"
        api31FontCache[cacheKey]?.let { return it }
        val built = try {
            val builder = Font.Builder(assets, path).setTtcIndex(ttcIndex)
            if (effectiveAxes.isNotEmpty()) {
                try {
                    builder.setFontVariationSettings(effectiveAxes)
                } catch (_: Throwable) {
                }
            }
            builder.build()
        } catch (_: Throwable) {
            try {
                Font.Builder(assets, path).setTtcIndex(ttcIndex).build()
            } catch (_: Throwable) {
                null
            }
        }
        if (built != null) {
            api31FontCache[cacheKey] = built
        }
        return built
    }

    private fun resolveStackTypeface(members: List<String>?, weight: Int, italic: Boolean): Typeface {
        if (members != null) {
            for (member in members) {
                when (member.lowercase()) {
                    "system-ui", "-apple-system", "ui-sans-serif", "sans-serif", "ui-rounded" ->
                        return createSystem(Typeface.SANS_SERIF, weight, italic)
                    "ui-serif", "serif" ->
                        return createSystem(Typeface.SERIF, weight, italic)
                    "ui-monospace", "monospace" ->
                        return createSystem(Typeface.MONOSPACE, weight, italic)
                    else -> {
                        val asset = assetForFamily(member, weight, italic)
                        if (asset != null) {
                            loadAssetTypeface(asset, weight, italic)?.let { return it }
                        }
                        resolveInstalledTypeface(member, weight, italic)?.let { return it }
                    }
                }
            }
        }
        return createSystem(Typeface.SANS_SERIF, weight, italic)
    }

    private fun resolveInstalledTypeface(name: String, weight: Int, italic: Boolean): Typeface? {
        val base = Typeface.create(name, Typeface.NORMAL)
        if (base == Typeface.DEFAULT) return null
        return createSystem(base, weight, italic)
    }

    private fun loadAssetTypeface(asset: FontAsset, weight: Int, italic: Boolean): Typeface? {
        val assetPath = asset.assetPath
        val axis = asset.weightAxisFor(weight)
        val base = try {
            typefaceCache.computeIfAbsent("asset:$assetPath?$axis") {
                if (axis == null) {
                    Typeface.createFromAsset(assets, assetPath)
                } else {
                    checkNotNull(Typeface.Builder(assets, assetPath).setFontVariationSettings(axis).build())
                }
            }
        } catch (_: Throwable) {
            return null
        }
        if (Build.VERSION.SDK_INT < 28) return base
        // Reapplying the requested weight can add synthetic bold beyond the face's range.
        if (axis != null) return if (italic) Typeface.create(base, base.weight, true) else base
        return if (italic || weight != 400) Typeface.create(base, weight, italic) else base
    }

    private fun createSystem(family: Typeface, weight: Int, italic: Boolean): Typeface {
        return if (Build.VERSION.SDK_INT >= 28) {
            Typeface.create(family, weight, italic)
        } else {
            val bold = weight >= 600
            val style = when {
                bold && italic -> Typeface.BOLD_ITALIC
                bold -> Typeface.BOLD
                italic -> Typeface.ITALIC
                else -> Typeface.NORMAL
            }
            Typeface.create(family, style)
        }
    }

    companion object {
        internal fun resolveStackAssetPathWith(
            members: List<String>,
            lookupAsset: (String) -> FontAsset?,
            isInstalled: (String) -> Boolean,
        ): FontAsset? {
            for (member in members) {
                when (member.lowercase()) {
                    "system-ui", "-apple-system", "ui-sans-serif", "sans-serif", "ui-rounded",
                    "ui-serif", "serif", "ui-monospace", "monospace",
                    -> return null
                    else -> {
                        lookupAsset(member)?.let { return it }
                        if (isInstalled(member)) return null
                    }
                }
            }
            return null
        }

        private fun normalize(s: String): String {
            val sb = StringBuilder(s.length)
            for (ch in s) {
                if (ch.isLetterOrDigit()) sb.append(ch.lowercaseChar())
            }
            return sb.toString()
        }
    }
}
