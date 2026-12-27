package app.lunta.ui

import android.content.ClipData
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.FileProvider
import app.lunta.AppModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*
import java.io.File
import java.util.Locale

/** Where US Letter is the paper size (else A4). */
private val LETTER = setOf("US", "CA", "MX", "PH", "CL", "CO", "VE", "PR", "GT", "CR", "PA", "DO", "SV", "NI")

/**
 * Export Comments… (ExportComments.swift on the iPhone): the paper's highlights and notes as a
 * document for co-reviewers or a supervisor, Markdown or PDF, each with its page and line in the PDF
 * (the manuscript's line numbers when it has them), its section or figure, and the note. Made by
 * the core on the phone (the PDF read with PDFium); shared from here.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ExportCommentsSheet(model: AppModel, paperId: String, onDismiss: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefs = remember { ctx.getSharedPreferences("comments", Context.MODE_PRIVATE) }
    // for a manuscript under review: not remembered, chosen each time
    var leaveOut by remember { mutableStateOf(false) }
    var includeBare by remember { mutableStateOf(prefs.getBoolean("includeBare", true)) }
    var group by remember { mutableStateOf(prefs.getBoolean("groupByColour", false)) }
    // explanations written by a language model (Explain on the Mac and iPhone), marked as such
    var explanations by remember { mutableStateOf(prefs.getBoolean("includeExplanations", true)) }
    var result by remember { mutableStateOf<CommentsExport?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(leaveOut, includeBare, group, explanations) {
        val lib = model.library ?: return@LaunchedEffect
        val opts = CommentsOptions(leaveOut, includeBare, group, Locale.getDefault().country.uppercase() in LETTER, explanations)
        runCatching { withContext(Dispatchers.IO) { lib.exportComments(paperId, opts, emptyList()) } }
            .onSuccess { result = it; failure = null }
            .onFailure { failure = it.message ?: "Couldn't make the document" }
    }
    fun share(pdf: Boolean) {
        val r = result ?: return
        scope.launch {
            val file = withContext(Dispatchers.IO) {
                val dir = File(ctx.cacheDir, "exports/comments").also { it.deleteRecursively(); it.mkdirs() }
                File(dir, r.fileName + if (pdf) ".pdf" else ".md").also { if (pdf) it.writeBytes(r.pdf) else it.writeText(r.markdown) }
            }
            val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.exports", file)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = if (pdf) "application/pdf" else "text/markdown"
                putExtra(Intent.EXTRA_STREAM, uri)
                putExtra(Intent.EXTRA_SUBJECT, r.fileName)
                clipData = ClipData.newUri(ctx.contentResolver, file.name, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            runCatching { ctx.startActivity(Intent.createChooser(send, if (pdf) "Share PDF" else "Share Markdown")) }
                .onFailure { model.error = "Couldn't share: ${it.message}" }
        }
    }
    ModalBottomSheet(onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp).verticalScroll(rememberScrollState())) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Export Comments", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton(onDismiss) { Text("Done") }
            }
            @Composable
            fun option(label: String, on: Boolean, set: (Boolean) -> Unit) {
                Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                    Switch(on, set)
                }
            }
            option("Leave out the paper's title and authors", leaveOut) { leaveOut = it }
            option("Include highlights without a note", includeBare) { includeBare = it; prefs.edit().putBoolean("includeBare", it).apply() }
            option("Group by color", group) { group = it; prefs.edit().putBoolean("groupByColour", it).apply() }
            option("Include explanations (written by a language model)", explanations) { explanations = it; prefs.edit().putBoolean("includeExplanations", it).apply() }
            Text(
                "Each highlight with its page and line in the PDF (the manuscript's line numbers when it has them), its section or figure, and your note. Made on this phone.",
                Modifier.padding(vertical = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            val r = result
            when {
                failure != null -> Text(failure!!, color = MaterialTheme.colorScheme.error)
                r == null -> Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(10.dp))
                    Text("Finding each passage in the PDF…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                else -> {
                    var s = if (r.comments == 1u) "1 highlight" else "${r.comments} highlights"
                    if (r.notLocated > 0u) s += " · ${r.notLocated} not found in the PDF (shown with their section)"
                    Text(s, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Surface(Modifier.fillMaxWidth().padding(vertical = 8.dp).heightIn(max = 280.dp), shape = MaterialTheme.shapes.medium, tonalElevation = 2.dp) {
                        Text(
                            r.markdown, Modifier.padding(10.dp).verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).testTag("comments-preview"),
                            fontFamily = FontFamily.Monospace, fontSize = 11.sp, lineHeight = 15.sp,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        OutlinedButton({ share(false) }) { Text("Share Markdown") }
                        Button({ share(true) }) { Text("Share PDF") }
                    }
                }
            }
        }
    }
}
