package com.crayen.domovoi.ui.common

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.ui.settings.QrCode
import com.crayen.domovoi.ui.theme.DomovoiTheme
import com.crayen.domovoi.ui.theme.Space

// Previews of the pieces that take plain values. Whole screens read the
// core's view, which Android Studio has no Rust core to build: those are
// drawn by the screenshot tests instead (`ScreenshotTest`, from the core's
// own views), whose recordings are in app/src/test/screenshots.

@Preview(name = "Thread states", showBackground = true)
@Preview(name = "Thread states, dark", showBackground = true, uiMode = android.content.res.Configuration.UI_MODE_NIGHT_YES)
@Composable
private fun StatusIconsPreview() {
    DomovoiTheme(dynamic = false) {
        Surface {
            Row(Modifier.padding(Space.l), horizontalArrangement = Arrangement.spacedBy(Space.l)) {
                listOf("working", "approval", "failed", "interrupted", "idle").forEach { StatusIcon(it) }
                StatusIcon("idle", unread = true)
            }
        }
    }
}

@Preview(name = "Pairing code", showBackground = true)
@Composable
private fun QrCodePreview() {
    DomovoiTheme(dynamic = false) {
        Surface { QrCode("domovoi://connect?ticket=example", Modifier.padding(Space.l).size(200.dp)) }
    }
}
