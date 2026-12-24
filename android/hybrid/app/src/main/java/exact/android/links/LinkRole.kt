package exact.android

import android.content.res.Resources
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo

// Resolve the ID on the first link. If Android omits this label, use English.
private object LinkRole {
    val id = Resources.getSystem().getIdentifier("granularity_label_link", "string", "android")
}

internal fun applyLinkRole(info: AccessibilityNodeInfo, node: SceneNode, view: View) {
    if (node.role == ROLE_LINK) {
        val label = view.resources.getText(LinkRole.id, "link")
        // AndroidX AccessibilityNodeInfoCompat.setRoleDescription uses this extras key.
        info.extras.putCharSequence("AccessibilityNodeInfo.roleDescription", label)
    }
}
