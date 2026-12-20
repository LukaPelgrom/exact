package exact.local.diagnostics

import exact.android.ExactModuleContext
import java.util.UUID

private val identity = UUID.randomUUID().toString()

suspend fun processIdentity(context: ExactModuleContext): String = identity
