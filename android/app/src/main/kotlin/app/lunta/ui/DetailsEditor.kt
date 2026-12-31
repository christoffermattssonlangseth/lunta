package app.lunta.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.lunta.AppModel
import app.lunta.DetailsEdit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.PaperMeta
import uniffi.lunta_core.resolveMetadata

/**
 * Edit Details: a paper's title, authors, publication, identifiers, abstract and keywords, saved
 * through the core (AppModel.updateDetails, with Undo). The fields and words of the Mac and iPhone
 * (MetadataEditor.swift) and Windows/Linux (editors.ts); Fill In from the DOI looks the DOI up
 * online, so a paper without online lookups doesn't offer it. What kind of work it is and its series
 * come with a DOI's record and aren't edited here (as on the other apps).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailsEditor(model: AppModel, id: String, onDone: () -> Unit) {
    val listed = model.paper(id) ?: run { LaunchedEffect(Unit) { onDone() }; return }
    // whole, with its abstract (the list's copy has none: saving that would clear it)
    val p = remember(id) { model.fullPaper(id) ?: listed }
    val scope = rememberCoroutineScope()
    var base by remember { mutableStateOf(p.meta) }   // what isn't edited here (work type, series…) comes from it
    var title by remember { mutableStateOf(p.meta.title) }
    var authors by remember { mutableStateOf(p.meta.authors.joinToString("\n")) }
    var journal by remember { mutableStateOf(p.meta.journal) }
    var date by remember { mutableStateOf(p.meta.date) }
    var volume by remember { mutableStateOf(p.meta.volume) }
    var issue by remember { mutableStateOf(p.meta.issue) }
    var pages by remember { mutableStateOf(p.meta.pages) }
    var publisher by remember { mutableStateOf(p.meta.publisher) }
    var doi by remember { mutableStateOf(p.meta.doi) }
    var pmid by remember { mutableStateOf(p.meta.pmid) }
    var pmcid by remember { mutableStateOf(p.meta.pmcid) }
    var arxiv by remember { mutableStateOf(p.meta.arxiv) }
    var url by remember { mutableStateOf(p.meta.url) }
    var abstract by remember { mutableStateOf(p.meta.abstractText) }
    var keywords by remember { mutableStateOf(p.meta.keywords.joinToString(", ")) }
    var busy by remember { mutableStateOf<String?>(null) }
    var note by remember { mutableStateOf<String?>(null) }

    fun read(): PaperMeta = base.copy(
        title = DetailsEdit.title(title),
        authors = DetailsEdit.authors(authors),
        journal = journal, date = date.trim(), volume = volume, issue = issue, pages = pages, publisher = publisher,
        doi = doi.trim(), pmid = pmid.trim(), pmcid = pmcid.trim(), arxiv = arxiv.trim(), url = url.trim(),
        abstractText = abstract, keywords = DetailsEdit.keywords(keywords),
    )
    fun fillIn() {
        val d = doi.trim()
        if (d.isEmpty()) { note = DetailsEdit.ENTER_DOI; return }
        busy = DetailsEdit.LOOKING_UP
        scope.launch {
            val m = withContext(Dispatchers.IO) { runCatching { resolveMetadata(d) }.getOrNull() }
            busy = null
            if (m == null || m.title.isBlank()) { note = DetailsEdit.NOT_FOUND; return@launch }
            val keep = abstract
            base = m
            title = m.title; authors = m.authors.joinToString("\n"); journal = m.journal; date = m.date
            volume = m.volume; issue = m.issue; pages = m.pages; publisher = m.publisher
            doi = m.doi.ifBlank { doi }; pmid = m.pmid.ifBlank { pmid }; pmcid = m.pmcid.ifBlank { pmcid }
            arxiv = m.arxiv.ifBlank { arxiv }; url = m.url.ifBlank { url }
            abstract = m.abstractText.ifBlank { keep }
            if (m.keywords.isNotEmpty()) keywords = m.keywords.joinToString(", ")
            note = DetailsEdit.FILLED_IN
        }
    }

    Dialog(onDone, DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false)) {
        Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text(DetailsEdit.TITLE) },
                    navigationIcon = { IconButton(onDone) { Icon(Icons.Filled.Close, "Cancel") } },
                    actions = {
                        TextButton({ model.updateDetails(id, read()); onDone() }, enabled = DetailsEdit.canSave(title) && busy == null) { Text("Save") }
                    },
                )
            },
        ) { pad ->
            Column(
                Modifier.padding(pad).fillMaxSize().imePadding().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                OutlinedTextField(
                    title, { title = it }, Modifier.fillMaxWidth(), label = { Text("Title") }, minLines = 2,
                    isError = !DetailsEdit.canSave(title),
                    supportingText = if (!DetailsEdit.canSave(title)) ({ Text(DetailsEdit.NEEDS_TITLE) }) else null,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                )
                OutlinedTextField(
                    authors, { authors = it }, Modifier.fillMaxWidth(), label = { Text("Authors, one per line") }, minLines = 3,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words),
                )

                Section("Publication")
                Field("Journal", journal) { journal = it }
                Field("Date or year", date, KeyboardType.Ascii) { date = it }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Field("Volume", volume, KeyboardType.Ascii, Modifier.weight(1f)) { volume = it }
                    Field("Issue", issue, KeyboardType.Ascii, Modifier.weight(1f)) { issue = it }
                    Field("Pages", pages, KeyboardType.Ascii, Modifier.weight(1f)) { pages = it }
                }
                Field("Publisher", publisher) { publisher = it }

                Section("Identifiers")
                Field("DOI", doi, KeyboardType.Uri) { doi = it }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Field("PubMed ID", pmid, KeyboardType.Number, Modifier.weight(1f)) { pmid = it }
                    Field("PMCID", pmcid, KeyboardType.Ascii, Modifier.weight(1f)) { pmcid = it }
                }
                Field("arXiv", arxiv, KeyboardType.Ascii) { arxiv = it }
                Field("Link", url, KeyboardType.Uri) { url = it }

                Section("Abstract")
                OutlinedTextField(abstract, { abstract = it }, Modifier.fillMaxWidth(), minLines = 5,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences))
                Field("Keywords, comma separated", keywords) { keywords = it }

                // looks the DOI up online: not for a paper kept from online lookups
                if (!p.noLookups) {
                    OutlinedButton(::fillIn, enabled = busy == null && doi.isNotBlank()) {
                        Icon(Icons.Outlined.Language, null); Spacer(Modifier.width(6.dp)); Text(DetailsEdit.FILL_IN)
                    }
                }
                busy?.let { b ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(8.dp))
                        Text(b, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        }
    }
}

@Composable
private fun Section(text: String) =
    Text(text, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)

@Composable
private fun Field(label: String, value: String, type: KeyboardType = KeyboardType.Text, modifier: Modifier = Modifier.fillMaxWidth(), onChange: (String) -> Unit) =
    OutlinedTextField(
        value, onChange, modifier, label = { Text(label) }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = type, imeAction = ImeAction.Next,
            capitalization = if (type == KeyboardType.Text) KeyboardCapitalization.Sentences else KeyboardCapitalization.None),
    )
