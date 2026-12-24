package exact.modules.exact_in_app_browser

import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import exact.android.ExactModuleContext

internal suspend fun openBrowser(context: ExactModuleContext, url: String): BrowserResult {
    require(url.toByteArray().size <= 4096 && url.none { it.isWhitespace() || it.isISOControl() || it == '\\' })
    val uri = Uri.parse(url).normalizeScheme()
    val host = requireNotNull(uri.host)
    require((uri.scheme == "http" || uri.scheme == "https") && host.isNotEmpty())
    require(uri.port in -1..65535 && (':' !in host || host.startsWith('[') && host.endsWith(']')))

    val manager = checkNotNull(context.androidContext).packageManager
    val service = Intent("android.support.customtabs.action.CustomTabsService")
    val providers = manager.queryIntentServices(service, 0).map { it.serviceInfo.packageName }
    val browser = Intent(Intent.ACTION_VIEW, Uri.parse("https://example.org/"))
    val preferred = manager.resolveActivity(browser, PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName

    val provider = providers.firstOrNull { it == preferred } ?: providers.firstOrNull()
        ?: error("No Custom Tabs provider")

    // CustomTabsIntent.EXTRA_SESSION must be present even without a warmed session.
    val tab = Intent(Intent.ACTION_VIEW, uri).apply {
        setPackage(provider)
        putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
    }
    context.present(tab)
    return BrowserResult(dismissed = true)
}
