package exact.android

import android.content.Context
import android.os.Build

@Suppress("DEPRECATION")
internal fun installedVersion(context: Context): Pair<String, String> {
    val info = context.packageManager.getPackageInfo(context.packageName, 0)
    val code = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
    return info.versionName.orEmpty() to code.toString()
}
