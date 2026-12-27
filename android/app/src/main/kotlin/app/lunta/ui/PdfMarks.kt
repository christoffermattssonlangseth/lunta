package app.lunta.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import app.lunta.AppModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*
import java.text.DateFormat
import java.util.Date

/** "Page 3 · Underline · Ann · 5 Mar 2021" (PDFMarks.swift's caption). */
fun pdfMarkCaption(o: PdfMarkImport): String {
    val kind = when (o.kind) {
        "underline" -> "Underline"; "strikeout" -> "Strikethrough"; "squiggly" -> "Squiggly underline"
        "note" -> "Note"; "text" -> "Text box"; else -> "Highlight"
    }
    val parts = mutableListOf("Page ${o.page.toInt() + 1}", kind)
    if (o.author.isNotEmpty()) parts += o.author
    if (o.highlight.created > 0) parts += DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(o.highlight.created))
    return parts.joinToString(" · ")
}

/**
 * Import Highlights from PDF (PDFMarks.swift on the iPhone): highlights and notes made in another
 * app that are in the paper's PDF, read by the core with PDFium (core/src/pdfmarks_read.rs), shown
 * first to choose from (never imported unasked: a review manuscript's PDF can carry an editor's
 * comments); the chosen ones become the paper's highlights and sync. On the phone.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ImportPdfMarksSheet(model: AppModel, paperId: String, onDone: () -> Unit, onDismiss: () -> Unit) {
    var marks by remember { mutableStateOf<List<PdfMark>?>(null) }
    var offered by remember { mutableStateOf<List<PdfMarkImport>>(emptyList()) }
    var problem by remember { mutableStateOf<String?>(null) }
    val chosen = remember { mutableStateListOf<String>() }
    val scope = rememberCoroutineScope()
    LaunchedEffect(paperId) {
        val lib = model.library ?: return@LaunchedEffect
        model.ensureFiles(paperId, FileKind.PDF)
        runCatching {
            withContext(Dispatchers.IO) {
                val path = lib.filePath(paperId, FileKind.PDF) ?: throw IllegalStateException("The PDF isn't on this phone.")
                val all = readPdfMarks(path)
                all to lib.pdfMarksToImport(paperId, all)
            }
        }.onSuccess { (all, o) ->
            marks = all; offered = o; chosen.clear(); chosen.addAll(o.map { it.key })
        }.onFailure { problem = it.message ?: "The PDF couldn't be read." }
    }
    ModalBottomSheet(onDismiss) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Import Highlights from PDF", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton(onDismiss) { Text("Cancel") }
            }
            val all = marks
            when {
                problem != null -> Text(problem!!, color = MaterialTheme.colorScheme.onSurfaceVariant)
                all == null -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                offered.isEmpty() -> Text(
                    if (all.isEmpty()) "This PDF has no highlights or notes made in another app." else "This PDF's highlights and notes are in Lunta already.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> {
                    Text(
                        if (offered.size == 1) "1 highlight or note made in another app" else "${offered.size} highlights and notes made in another app",
                        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    LazyColumn(Modifier.heightIn(max = 460.dp).padding(vertical = 8.dp)) {
                        items(offered, key = { it.key }) { o ->
                            val on = o.key in chosen
                            Row(
                                Modifier.fillMaxWidth().clickable { if (on) chosen.remove(o.key) else chosen.add(o.key) }
                                    .padding(vertical = 6.dp).testTag("pdfmark-row"),
                                verticalAlignment = Alignment.Top,
                            ) {
                                Checkbox(on, { v -> if (v) chosen.add(o.key) else chosen.remove(o.key) })
                                Box(Modifier.padding(top = 12.dp).width(4.dp).height(36.dp).background(HighlightColors[o.highlight.color] ?: HighlightColors.getValue("yellow")))
                                Column(Modifier.padding(start = 10.dp, top = 8.dp)) {
                                    val h = o.highlight
                                    if (h.quote.isNotEmpty()) Text(h.quote, maxLines = 4)
                                    if (h.note.isNotEmpty()) Text(h.note, maxLines = 4, style = MaterialTheme.typography.bodySmall,
                                        color = if (h.quote.isEmpty()) Color.Unspecified else MaterialTheme.colorScheme.onSurfaceVariant)
                                    Text(pdfMarkCaption(o), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                    Text("They sync to your other devices. The PDF itself isn't changed.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Button(
                        {
                            val lib = model.library ?: return@Button
                            scope.launch {
                                runCatching { withContext(Dispatchers.IO) { lib.importPdfMarks(paperId, all, chosen.toList()) } }
                                onDone()
                            }
                        },
                        Modifier.fillMaxWidth().padding(top = 12.dp),
                        enabled = chosen.isNotEmpty(),
                    ) { Text(if (chosen.isEmpty()) "Import" else "Import ${chosen.size}") }
                }
            }
        }
    }
}
