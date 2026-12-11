package org.retrostack.trs80.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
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
 * What Copy Diagnostics puts on the clipboard: the app's lines under their own heading, then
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

/**
 * Settings' About page: the icon, the name and which build this is; the engine's lines and the
 * system and device; whose work it is; and Licences, Copy Diagnostics and Report a Problem, as
 * the desktop's About and Help menu have them.
 */
@Composable
fun AboutPage(machine: Machine) {
    val context = LocalContext.current
    val app = remember { thisApp() }
    val about = remember { runCatching { Machine.about() }.getOrNull() }
    var licences by remember { mutableStateOf(false) }
    var said by remember { mutableStateOf<String?>(null) }
    if (licences) {
        Licences { licences = false }
        return
    }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(64.dp)
                    .clip(MaterialTheme.shapes.large)
                    .background(colorResource(R.color.ic_launcher_background)),
            ) {
                Image(
                    painterResource(R.drawable.ic_launcher_foreground),
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize(),
                )
            }
            Column(Modifier.padding(start = 16.dp)) {
                Text(about?.name ?: stringResource(R.string.app_name), style = MaterialTheme.typography.headlineSmall)
                Text(app.first(), style = MaterialTheme.typography.bodyMedium)
            }
        }
        Section(footer = about?.copyright?.joinToString("\n")) {
            for (line in app.drop(1) + about?.engine.orEmpty()) {
                Text(
                    line,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(vertical = 4.dp),
                )
            }
        }
        Section {
            SettingRow(
                stringResource(R.string.licences),
                info = "",
                modifier = Modifier.clickable(role = Role.Button) { licences = true },
            )
            RowRule()
            SettingRow(
                stringResource(R.string.copy_diagnostics),
                info = "",
                modifier = Modifier.clickable(role = Role.Button) { said = copyDiagnostics(context, machine) },
            )
            RowRule()
            SettingRow(
                stringResource(R.string.report_a_problem),
                info = "",
                modifier = Modifier.clickable(role = Role.Button) { said = reportProblem(context) },
            )
        }
        said?.let { Note(it) }
    }
}

/** The project's licence and `NOTICE.md`, as they are compiled in, with the way back to About. */
@Composable
private fun Licences(onBack: () -> Unit) {
    val all = remember { runCatching { Machine.licences() }.getOrDefault(emptyList()) }
    Column(Modifier.fillMaxWidth()) {
        TextButton(onClick = onBack) { Text(stringResource(R.string.about)) }
        for ((title, text) in all) {
            Text(
                title,
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.padding(top = 8.dp, bottom = 4.dp),
            )
            Text(text, style = Mono.copy(fontSize = MaterialTheme.typography.bodySmall.fontSize))
        }
    }
}

/** Copy Diagnostics: the app's lines and the engine's on the clipboard, and what to say of it. */
fun copyDiagnostics(context: Context, machine: Machine): String {
    val text = diagnosticsText(thisApp(), machine.diagnostics())
    val board = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        ?: return "there is no clipboard to copy to"
    board.setPrimaryClip(ClipData.newPlainText("TRS-80 diagnostics", text))
    return "copied ${text.lines().size} lines: the app, the engine and this machine"
}

/** Report a Problem: the issues page in the browser, or why it could not be opened. */
fun reportProblem(context: Context): String? {
    val report = runCatching { Machine.about().report }.getOrDefault("")
    return try {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(report)))
        null
    } catch (e: ActivityNotFoundException) {
        "there is no browser to open $report in"
    }
}
