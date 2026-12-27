package app.lunta.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.lunta.AppModel
import app.lunta.Screen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.*

/** Whether OpenAlex can be asked about the paper (by DOI, PubMed ID or arXiv id). */
fun canConnect(p: Paper): Boolean = p.meta.doi.isNotBlank() || p.meta.pmid.isNotBlank() || p.meta.arxiv.isNotBlank()

/**
 * Citations & similar papers (ConnectedPapers.swift on the iPhone): the works citing the paper,
 * its references and similar papers, from OpenAlex (core/src/connected.rs), each in the library
 * (Open) or added with one tap. OpenAlex is asked only when the sheet opens; the core keeps the
 * answer for a few hours.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun ConnectedSheet(model: AppModel, paperId: String, onDismiss: () -> Unit) {
    var found by remember { mutableStateOf<PaperConnections?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var list by remember { mutableIntStateOf(0) }
    val added = remember { mutableStateMapOf<String, String>() }   // DOI -> library id, added here
    val adding = remember { mutableStateListOf<String>() }
    val scope = rememberCoroutineScope()
    LaunchedEffect(paperId) {
        val lib = model.library ?: return@LaunchedEffect
        withContext(Dispatchers.IO) { runCatching { lib.paperConnections(paperId, false) } }
            .onSuccess { found = it }.onFailure { failed = "OpenAlex couldn't be reached: ${it.message}" }
    }
    ModalBottomSheet(onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = 24.dp).padding(bottom = 24.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Citations & similar papers", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                TextButton(onDismiss) { Text("Done") }
            }
            val f = found
            val names = listOf("Cited by", "References", "Similar")
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                names.forEachIndexed { i, name ->
                    val n = when {
                        f == null || f.openalex.isEmpty() -> 0u
                        i == 0 -> f.citedByCount
                        i == 1 -> maxOf(f.referencesCount, f.references.size.toUInt())
                        else -> f.similar.size.toUInt()
                    }
                    FilterChip(list == i, { list = i }, { Text(if (n > 0u) "$name $n" else name) }, Modifier.testTag("connected-tab-$i"))
                }
            }
            Spacer(Modifier.height(8.dp))
            when {
                failed != null -> Text(failed!!, color = MaterialTheme.colorScheme.onSurfaceVariant)
                f == null -> Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text("Asking OpenAlex…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                f.openalex.isEmpty() -> Text("OpenAlex doesn't have this paper yet.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                else -> {
                    val hits = when (list) { 0 -> f.citedBy; 1 -> f.references; else -> f.similar }
                    fun inLibrary(h: DiscoverHit): String? = h.inLibrary ?: added[h.meta.doi.lowercase()]
                    if (list == 1 && hits.isNotEmpty()) {
                        val missing = hits.filter { inLibrary(it) == null && it.meta.doi.isNotBlank() && it.meta.doi.lowercase() !in adding }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("${hits.size - hits.count { inLibrary(it) == null }} of ${hits.size} in your library", Modifier.weight(1f),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (missing.isNotEmpty()) TextButton({
                                scope.launch {
                                    for (h in missing) {
                                        val k = h.meta.doi.lowercase()
                                        adding.add(k)
                                        model.addQuickly(h.meta.doi, h.meta)?.let { added[k] = it }
                                        adding.remove(k)
                                    }
                                }
                            }) { Text("Add all missing (${missing.size})") }
                        }
                    }
                    if (hits.isEmpty()) Text(
                        when (list) { 0 -> "OpenAlex knows of no papers citing this one yet."; 1 -> "OpenAlex has no references for this paper."; else -> "OpenAlex lists no similar papers for this one." },
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    LazyColumn(Modifier.heightIn(max = 520.dp)) {
                        items(hits) { h ->
                            val k = h.meta.doi.lowercase()
                            Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.Top) {
                                Column(Modifier.weight(1f)) {
                                    Text(h.meta.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 3, overflow = TextOverflow.Ellipsis)
                                    val who = h.meta.authors.firstOrNull()?.let { if (h.meta.authors.size > 1) "$it et al." else it } ?: ""
                                    Text(listOf(who, h.meta.journal, h.meta.date.take(4), if (h.citedBy > 0u) "cited ${h.citedBy}" else "").filter { it.isNotBlank() }.joinToString(" · "),
                                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                val id = inLibrary(h)
                                when {
                                    id != null -> TextButton({ onDismiss(); model.push(Screen.Info(id)) }) { Text("Open") }
                                    k in adding -> CircularProgressIndicator(Modifier.size(18.dp).padding(top = 6.dp), strokeWidth = 2.dp)
                                    h.meta.doi.isNotBlank() -> TextButton({
                                        scope.launch { adding.add(k); model.addQuickly(h.meta.doi, h.meta)?.let { added[k] = it }; adding.remove(k) }
                                    }) { Text("Add") }
                                }
                            }
                        }
                    }
                    f.problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
                    if (list == 0 && f.citedByCount.toInt() > f.citedBy.size) Text("The ${f.citedBy.size} most cited of ${f.citedByCount} papers citing it.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}
