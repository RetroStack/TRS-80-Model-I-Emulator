package org.retrostack.trs80.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.BuildConfig
import org.retrostack.trs80.Machine
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/*
 * Which build this is, and what a maintainer asks for first.
 *
 * Neither phone said which version it was, so a report could only say "the app", and nothing
 * on either could be copied out at all. The engine's half (its version, commit, snapshot format
 * and the machine's state) is built in Rust so both phones paste the same sections; this file
 * adds what only Android knows: the package, the system and the device.
 */

/** The app's lines: the package's version and build, the system, and the device. Plain, for the tests. */
fun appLines(
    version: String,
    build: Int,
    release: String,
    api: Int,
    maker: String,
    model: String,
    abi: String,
): List<String> = listOf(
    "app $version (build $build)",
    "Android $release (API $api)",
    "$maker $model, $abi",
)

/**
 * What Copy diagnostics puts on the clipboard: the app's lines under their own heading, then
 * the engine's sections as Rust wrote them. Nothing else: no key, no transcript, no source.
 */
fun diagnosticsText(app: List<String>, engine: String): String =
    "## app\n" + app.joinToString("\n") + "\n\n" + engine.trimEnd() + "\n"

private fun thisApp(): List<String> = appLines(
    BuildConfig.VERSION_NAME,
    BuildConfig.VERSION_CODE,
    Build.VERSION.RELEASE,
    Build.VERSION.SDK_INT,
    Build.MANUFACTURER,
    Build.MODEL,
    Build.SUPPORTED_ABIS.firstOrNull() ?: "?",
)

/** The foot of Setup: which build this is, and Copy diagnostics, which says it copied. */
@Composable
fun AboutBlock(machine: Machine) {
    val context = LocalContext.current
    val app = remember { thisApp() }
    val engine = remember { runCatching { Machine.about() }.getOrDefault(emptyList()) }
    var said by remember { mutableStateOf<String?>(null) }
    Column(Modifier.padding(top = 12.dp)) {
        Heading(stringResource(R.string.about))
        for (line in app + engine) {
            Text(line, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        OutlinedButton(
            onClick = {
                val text = diagnosticsText(app, machine.diagnostics())
                val board = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                said = if (board == null) {
                    "there is no clipboard to copy to"
                } else {
                    board.setPrimaryClip(ClipData.newPlainText("TRS-80 diagnostics", text))
                    "copied ${text.lines().size} lines: the app, the engine and this machine"
                }
            },
            modifier = Modifier.padding(top = 6.dp),
        ) { Text(stringResource(R.string.copy_diagnostics)) }
        said?.let {
            Text(it, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
