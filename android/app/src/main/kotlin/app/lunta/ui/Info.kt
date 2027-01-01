package app.lunta.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Article
import androidx.compose.material.icons.filled.*
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.unit.dp
import app.lunta.*
import kotlinx.coroutines.launch
import uniffi.lunta_core.CitationStyle
import uniffi.lunta_core.FileKind

/** A paper's info page: details, abstract, folders and tags, cite, files and the Read button. */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun InfoScreen(model: AppModel, id: String) {
    val p = model.paper(id)
    if (p == null) { LaunchedEffect(Unit) { model.pop() }; return }
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var organizing by remember { mutableStateOf(false) }
    var editingDetails by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var remaking by remember { mutableStateOf(false) }
    var connected by remember { mutableStateOf(false) }
    var citationMap by remember(p.id) { mutableStateOf(false) }
    var citation by remember { mutableStateOf<Pair<String, String>?>(null) }
    // a citation of a retracted paper, waiting for Cite Anyway: (label, text, the warning)
    var askCite by remember { mutableStateOf<Triple<String, String, String>?>(null) }
    fun copyCitation(label: String, text: String) {
        val warning = model.checks.citeWarning(p)
        if (warning != null) { askCite = Triple(label, text, warning); return }
        copyText(ctx, "$label citation", text)
        citation = label to text
    }
    var menu by remember { mutableStateOf(false) }
    val files by produceState(emptySet<String>(), p.id, p.hasEpub, p.hasPdf) { value = model.availableFiles(p.id) }
    val hasEpub = p.hasEpub || "book.epub" in files
    val hasPdf = p.hasPdf || "paper.pdf" in files
    // a scanned PDF (no text layer) and no reading view: Recognize text in place of Make reading view
    LaunchedEffect(p.id, hasEpub, hasPdf) { model.checkScanned(p.id) }
    val scanned = !hasEpub && hasPdf && model.scannedPdf[p.id] == true
    // Replace PDF…: the file picked, and what replacing does to the highlights made in the PDF it has
    var replacing by remember { mutableStateOf<Pair<ByteArray, String>?>(null) }
    val pickPdf = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        val u = uri ?: return@rememberLauncherForActivityResult
        if (!hasPdf) {
            ctx.contentResolver.openInputStream(u)?.let { model.attachPdf(p.id, it) }
        } else scope.launch {
            val data = model.readBytes(ctx.contentResolver, u)
            if (data == null) model.error = "Couldn't read that PDF."
            else replacing = data to model.pdfReplaceWarning(p.id, data)
        }
    }
    val folders = model.collections.filter { it.id in p.collections }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {},
                navigationIcon = { IconButton({ model.pop() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
                actions = {
                    IconButton({ model.toggleStar(p) }) {
                        Icon(if (p.starred) Icons.Filled.Star else Icons.Outlined.StarOutline, "Star", tint = if (p.starred) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    IconButton({ model.toggleMustRead(p) }) {
                        Icon(if (p.mustRead) Icons.Filled.Bookmark else Icons.Outlined.BookmarkBorder, "Must Read", tint = if (p.mustRead) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Box {
                        IconButton({ menu = true }) { Icon(Icons.Filled.MoreVert, "More") }
                        DropdownMenu(menu, { menu = false }) {
                            DropdownMenuItem({ Text(if (p.read) "Mark as unread" else "Mark as read") }, { menu = false; model.toggleRead(p) })
                            DropdownMenuItem({ Text("Edit Details…") }, { menu = false; editingDetails = true }, leadingIcon = { Icon(Icons.Outlined.Edit, null) })
                            DropdownMenuItem({ Text("Folders & tags…") }, { menu = false; organizing = true })
                            // a confidential paper (a manuscript under review): no AI model gets it, agents or on-device
                            DropdownMenuItem({ Text("Keep away from AI") }, { menu = false; model.toggleKeepFromAi(p) },
                                leadingIcon = { Icon(Icons.Outlined.Lock, null) },
                                trailingIcon = { if (p.keepFromAi) Icon(Icons.Filled.Check, "On") })
                            DropdownMenuItem({ Text("Share as BibTeX") }, { menu = false; LibraryImport.share(model, ctx, listOf(p.id), ris = false, name = p.citeKey.ifBlank { p.meta.title }) })
                            DropdownMenuItem({ Text("Share as RIS") }, { menu = false; LibraryImport.share(model, ctx, listOf(p.id), ris = true, name = p.citeKey.ifBlank { p.meta.title }) })
                            // the paper's link in the apps (lunta://open?id=…, as the Mac and the agents give it)
                            DropdownMenuItem({ Text("Copy link") }, { menu = false; copyText(ctx, "link", "lunta://open?id=${p.id}") })
                            // replaces the reading view there is: asks first
                            if (hasEpub) DropdownMenuItem({ Text("Remake reading view…") }, { menu = false; remaking = true })
                            DropdownMenuItem({ Text("Delete paper…") }, { menu = false; deleting = true })
                        }
                    }
                },
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { pad ->
        Column(Modifier.padding(pad).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 32.dp)) {
            Text(p.meta.title.ifBlank { "Untitled" }, style = MaterialTheme.typography.headlineSmall)
            if (p.meta.authors.isNotEmpty()) {
                Spacer(Modifier.height(8.dp))
                Text(p.meta.authors.joinToString(", "), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            val venue = listOf(p.meta.journal, p.meta.date.take(4)).filter { it.isNotBlank() }.joinToString(", ")
            if (venue.isNotEmpty()) Text(venue, Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodyMedium, fontStyle = FontStyle.Italic)
            if (p.meta.doi.isNotBlank()) {
                TextButton(
                    { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://doi.org/${p.meta.doi}"))) },
                    contentPadding = PaddingValues(0.dp),
                ) { Text("doi:${p.meta.doi}", style = MaterialTheme.typography.bodySmall) }
            }
            // title, authors, journal, identifiers, abstract (DetailsEditor.kt)
            TextButton({ editingDetails = true }, contentPadding = PaddingValues(0.dp)) {
                Icon(Icons.Outlined.Edit, null, Modifier.size(18.dp)); Spacer(Modifier.width(6.dp)); Text("Edit Details")
            }

            // just added: its details, PDF and reading view on their way, or why its details weren't found
            model.adding[p.id]?.let { stage ->
                Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(stage, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            model.addProblems[p.id]?.let { why ->
                Column(Modifier.padding(top = 12.dp)) {
                    Text(why, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    OutlinedButton({ model.retryAdd(p.id) }, Modifier.padding(top = 6.dp)) { Text("Retry") }
                }
            }

            Spacer(Modifier.height(16.dp))
            // Read: the reading view when there is one, else the PDF
            Button(
                onClick = {
                    scope.launch {
                        if (hasEpub) { model.ensureFiles(p.id, FileKind.EPUB); model.markRead(p.id); model.push(Screen.Reader(p.id, false)) }
                        else if (hasPdf) { model.ensureFiles(p.id, FileKind.PDF); model.markRead(p.id); model.push(Screen.Reader(p.id, true)) }
                    }
                },
                enabled = hasEpub || hasPdf, modifier = Modifier.fillMaxWidth(),
            ) {
                Icon(Icons.Filled.AutoStories, null)
                Spacer(Modifier.width(8.dp))
                Text(if (hasEpub || hasPdf) "Read" else "No full text yet")
            }
            FlowRow(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (hasPdf && hasEpub) OutlinedButton({
                    scope.launch { model.ensureFiles(p.id, FileKind.PDF); model.markRead(p.id); model.push(Screen.Reader(p.id, true)) }
                }) { Icon(Icons.Outlined.PictureAsPdf, null); Spacer(Modifier.width(6.dp)); Text("Open PDF") }
                if (scanned) {
                    // a scanned PDF: its pages read on this device, then its reading view made from them
                    OutlinedButton({ model.recognizeText(p.id) }, enabled = model.status == null) {
                        Icon(Icons.Outlined.DocumentScanner, null); Spacer(Modifier.width(6.dp)); Text("Recognize text")
                    }
                } else if (!hasEpub && (hasPdf || p.meta.doi.isNotBlank() || p.meta.pmcid.isNotBlank() || p.meta.arxiv.isNotBlank())) {
                    OutlinedButton({ model.makeReadingView(p.id) }) { Icon(Icons.AutoMirrored.Outlined.Article, null); Spacer(Modifier.width(6.dp)); Text("Make reading view") }
                }
                if (model.journalUrl(p) != null) {
                    OutlinedButton({ model.push(Screen.Journal(p.id)) }) { Icon(Icons.Outlined.Language, null); Spacer(Modifier.width(6.dp)); Text("Journal page") }
                }
                if (!hasPdf) {
                    OutlinedButton({ pickPdf.launch(arrayOf("application/pdf")) }) { Icon(Icons.Outlined.FileOpen, null); Spacer(Modifier.width(6.dp)); Text("Add PDF from Files") }
                    if (p.meta.doi.isNotBlank() || p.meta.arxiv.isNotBlank()) {
                        OutlinedButton({ model.findPdf(p.id) }) { Icon(Icons.Outlined.Search, null); Spacer(Modifier.width(6.dp)); Text("Find PDF") }
                    }
                } else {
                    TextButton({ pickPdf.launch(arrayOf("application/pdf")) }) { Text("Replace PDF…") }
                }
                // cited by, references and similar papers, from OpenAlex when tapped (Connected.kt)
                if (canConnect(p)) {
                    OutlinedButton({ connected = true }) { Icon(Icons.Outlined.Hub, null); Spacer(Modifier.width(6.dp)); Text("Citations") }
                    OutlinedButton({ citationMap = true }, enabled = !p.noLookups) {
                        Icon(Icons.Outlined.Map, null)
                        Spacer(Modifier.width(6.dp))
                        Text("Citation Map…")
                    }
                }
            }
            if (scanned) {
                Text("This PDF is a scanned image with no text. Recognize text reads its pages on this device, then makes the reading view from them; nothing is uploaded.",
                    Modifier.padding(top = 8.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            // Find PDF: free to read on a site that doesn't let apps download its PDFs (PubMed Central)
            val free = model.freeToRead[p.id]
            if (free != null && !hasPdf) {
                Card(Modifier.fillMaxWidth().padding(top = 12.dp)) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(free.note, style = MaterialTheme.typography.bodyMedium)
                        Button({ runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(free.url))) } }) {
                            Icon(Icons.Outlined.OpenInBrowser, null); Spacer(Modifier.width(6.dp)); Text("Open on ${free.label}")
                        }
                        Text("Download the PDF there, then tap Add PDF from Files and pick it from Downloads.",
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            // the list's copy has no abstract: the paper's own, again when its details change
            val abstractText = remember(p) { model.fullPaper(id)?.meta?.abstractText.orEmpty() }
            if (abstractText.isNotBlank()) {
                Spacer(Modifier.height(20.dp))
                SectionTitle("Abstract")
                Text(abstractText, style = MaterialTheme.typography.bodyMedium)
            }

            Spacer(Modifier.height(20.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                SectionTitle("Folders & Tags", Modifier.weight(1f))
                TextButton({ organizing = true }) { Text("Edit") }
            }
            if (folders.isEmpty() && p.tags.isEmpty()) Text("Not in any folder, no tags.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (f in folders) AssistChip({ model.push(Screen.Papers(Place.Folder(f.id))) }, { Text(f.name) }, leadingIcon = { Icon(Icons.Outlined.Folder, null, Modifier.size(18.dp)) })
                for (t in p.tags) AssistChip({ model.push(Screen.Papers(Place.Tag(t))) }, { Text(t) }, leadingIcon = { Icon(Icons.Outlined.Sell, null, Modifier.size(18.dp)) })
            }

            Spacer(Modifier.height(20.dp))
            SectionTitle("Cite")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((style, label) in listOf(CitationStyle.APA to "APA", CitationStyle.VANCOUVER to "Vancouver", CitationStyle.NATURE to "Nature")) {
                    OutlinedButton({
                        model.cite(p, style)?.let { text -> copyCitation(label, text) }
                    }, contentPadding = PaddingValues(horizontal = 12.dp)) { Text(label) }
                }
                OutlinedButton({
                    model.latexCite(p)?.let { text -> copyCitation("\\cite", text) }
                }, contentPadding = PaddingValues(horizontal = 12.dp)) { Text("\\cite") }
            }
            if (p.citeKey.isNotEmpty()) Text(
                "Cite key: ${p.citeKey}", Modifier.padding(top = 6.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            citation?.let { (label, text) ->
                Card(Modifier.padding(top = 8.dp).fillMaxWidth(), colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
                    Column(Modifier.padding(12.dp)) {
                        Text("$label · copied", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                        Text(text, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }

            Spacer(Modifier.height(24.dp))
            Text(
                listOfNotNull(
                    if (hasEpub) "Reading view" else null, if (hasPdf) "PDF" else null,
                    if (p.annotationCount > 0u) "${p.annotationCount} highlight${if (p.annotationCount == 1u) "" else "s"}" else null,
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(16.dp))
            TextButton({ deleting = true }, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) {
                Icon(Icons.Outlined.Delete, null); Spacer(Modifier.width(6.dp)); Text("Delete Paper")
            }
        }
    }
    askCite?.let { (label, text, warning) ->
        AlertDialog(
            onDismissRequest = { askCite = null },
            title = { Text("Cite a retracted paper?") },
            text = { Text(warning) },
            confirmButton = { TextButton({ askCite = null; copyText(ctx, "$label citation", text); citation = label to text }) { Text("Cite Anyway") } },
            dismissButton = { TextButton({ askCite = null }) { Text("Cancel") } },
        )
    }
    if (organizing) OrganizeSheet(model, p.id) { organizing = false }
    if (editingDetails) DetailsEditor(model, p.id) { editingDetails = false }
    if (connected) ConnectedSheet(model, p.id) { connected = false }
    if (citationMap && canConnect(p) && !p.noLookups) CitationMapDialog(model, p.id) { citationMap = false }
    if (remaking) AlertDialog(
        onDismissRequest = { remaking = false },
        title = { Text("Remake the reading view?") },
        text = {
            Text("Lunta makes the reading view again from the best source it can find now (the publisher’s text, arXiv or the PDF). " +
                "Your highlights and notes are kept and found again in the new text by their words; a few may need checking if the text changed. " +
                "If no new reading view can be made, the current one stays.")
        },
        confirmButton = { TextButton({ remaking = false; model.makeReadingView(p.id, again = true) }) { Text("Remake") } },
        dismissButton = { TextButton({ remaking = false }) { Text("Cancel") } },
    )
    replacing?.let { (data, warning) ->
        AlertDialog(
            onDismissRequest = { replacing = null },
            title = { Text("Replace the PDF of “${p.meta.title}”?") },
            text = { Text(warning) },
            confirmButton = { TextButton({ replacing = null; model.attachPdf(p.id, data.inputStream()) }) { Text("Replace PDF") } },
            dismissButton = { TextButton({ replacing = null }) { Text("Cancel") } },
        )
    }
    if (deleting) AlertDialog(
        onDismissRequest = { deleting = false },
        title = { Text("Move to Recently Deleted?") },
        text = { Text("“${p.meta.title}” leaves your library on every device that syncs it. You can put it back later.") },
        confirmButton = { TextButton({ deleting = false; model.pop(); model.deletePaper(p.id) }, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) { Text("Delete") } },
        dismissButton = { TextButton({ deleting = false }) { Text("Cancel") } },
    )
}

@Composable
private fun SectionTitle(text: String, modifier: Modifier = Modifier) =
    Text(text, modifier.padding(bottom = 6.dp), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)

fun copyText(ctx: Context, label: String, text: String) {
    (ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText(label, text))
    Toast.makeText(ctx, "Copied $label", Toast.LENGTH_SHORT).show()
}
