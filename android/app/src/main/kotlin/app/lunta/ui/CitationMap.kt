package app.lunta.ui

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.lunta.AppModel
import app.lunta.Screen
import app.lunta.ui.CitationMapLayout.Relation
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.CitationMap
import uniffi.lunta_core.MapLink
import uniffi.lunta_core.MapNode

/** The map lives only as long as this dialog. Both views act on the same core records. */
private class MapSession(val model: AppModel, val scope: CoroutineScope, val dismiss: () -> Unit) {
    var map by mutableStateOf<CitationMap?>(null)
    var failure by mutableStateOf<String?>(null)
    var selected by mutableStateOf<String?>(null)
    var exploring by mutableStateOf<String?>(null)
    var adding by mutableStateOf<String?>(null)
    val errors = mutableStateMapOf<String, String>()

    private val looking = mutableSetOf<String>()

    fun loadAbstract(node: MapNode) {
        val lib = model.library ?: return
        if (node.abstractChecked || !looking.add(node.key)) return
        scope.launch {
            val text = withContext(Dispatchers.IO) { runCatching { lib.mapAbstract(node.hit.meta) }.getOrDefault("") }
            val current = map ?: return@launch
            map = current.copy(nodes = current.nodes.map {
                if (it.key != node.key || it.abstractChecked) it
                else it.copy(abstractChecked = true, hit = it.hit.copy(meta = it.hit.meta.copy(abstractText = text)))
            })
            looking.remove(node.key)
        }
    }

    suspend fun load(id: String, refresh: Boolean) {
        failure = null
        val lib = model.library
        if (lib == null) {
            failure = "The library isn't open."
            return
        }
        withContext(Dispatchers.IO) { runCatching { lib.citationMap(id, refresh) } }
            .onSuccess { map = it }
            .onFailure { failure = it.message ?: "Couldn't make the citation map." }
    }

    fun open(node: MapNode) {
        val id = node.hit.inLibrary ?: return
        dismiss()
        if (!node.seed) model.push(Screen.Info(id))
    }

    // Explore returns a whole new map. Serialize edits so a late reply can't undo another change.
    val busy get() = exploring != null || adding != null

    fun explore(node: MapNode) {
        val lib = model.library ?: return
        val current = map ?: return
        if (busy) return
        val key = node.key
        selected = key
        exploring = key
        errors.remove(key)
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { lib.citationMapExplore(current, key, false) } }
                .onSuccess { next ->
                    // Keep answers received while Explore was in flight.
                    val before = map?.nodes.orEmpty().associateBy { it.key }
                    map = next.copy(nodes = next.nodes.map { n ->
                        val old = before[n.key]
                        if (n.abstractChecked || old?.abstractChecked != true) n
                        else n.copy(abstractChecked = true, hit = n.hit.copy(meta = n.hit.meta.copy(abstractText = old.hit.meta.abstractText)))
                    })
                }
                .onFailure { errors[key] = it.message ?: "Couldn't explore this paper." }
            exploring = null
        }
    }

    fun add(node: MapNode) {
        if (busy || map == null) return
        val meta = node.hit.meta
        adding = node.key
        errors.remove(node.key)
        scope.launch {
            // the paper's identifier as Add would take it typed in (a work found only by title: its title)
            val input = when {
                meta.doi.isNotBlank() -> meta.doi
                meta.pmid.isNotBlank() -> "PMID:${meta.pmid}"
                meta.arxiv.isNotBlank() -> "arXiv:${meta.arxiv}"
                else -> meta.title
            }
            val id = model.addQuickly(input, meta)
            if (id == null) {
                errors[node.key] = "Couldn't add this paper to your library."
            } else {
                val current = map ?: return@launch
                // Keep the original key for every edge and for later calls to Explore.
                map = current.copy(nodes = current.nodes.map {
                    if (it.key == node.key) it.copy(hit = it.hit.copy(inLibrary = id)) else it
                })
                // InfoScreen reads the model's list, which can still be waiting for finishAdd.
                try {
                    model.reload()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    errors[node.key] = e.message ?: "Added the paper but couldn't reload the library."
                }
            }
            adding = null
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CitationMapDialog(model: AppModel, paperId: String, onDismiss: () -> Unit) {
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val scope = rememberCoroutineScope()
        val session = remember(paperId) { MapSession(model, scope, onDismiss) }
        var attempt by remember { mutableIntStateOf(0) }
        val context = LocalContext.current
        val prefs = remember(context) { context.getSharedPreferences("citationMap", Context.MODE_PRIVATE) }
        var timeline by remember { mutableStateOf(prefs.getBoolean("timeline", false)) }
        var list by remember { mutableStateOf(false) }
        var similar by remember { mutableStateOf(false) }
        val done = remember { FocusRequester() }
        LaunchedEffect(done) { done.requestFocus() }
        LaunchedEffect(session, attempt) { session.load(paperId, refresh = attempt > 0) }
        Surface(Modifier.fillMaxSize().testTag("citation-map").onPreviewKeyEvent {
            if (it.type == KeyEventType.KeyDown && it.key == Key.Escape) {
                onDismiss()
                true
            } else false
        }) {
            Column(Modifier.safeDrawingPadding()) {
                Row(Modifier.padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("Citation Map", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                    TextButton(onDismiss, Modifier.focusRequester(done)) { Text("Done") }
                }
                val map = session.map
                if (map == null) {
                    Column(Modifier.fillMaxSize().padding(24.dp), verticalArrangement = Arrangement.Center,
                        horizontalAlignment = Alignment.CenterHorizontally) {
                        val why = session.failure
                        if (why == null) {
                            CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                            Text("Asking OpenAlex…", Modifier.padding(top = 8.dp))
                        } else {
                            Warning(why)
                            TextButton({ attempt++ }) { Text("Try Again") }
                        }
                    }
                    return@Column
                }
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (byYear in listOf(false, true)) {
                        FilterChip(!list && timeline == byYear, {
                            list = false
                            timeline = byYear
                            prefs.edit().putBoolean("timeline", byYear).apply()
                        }, { Text(if (byYear) "Timeline" else "Network") })
                    }
                    FilterChip(list, { list = true }, { Text("List") })
                    Row(Modifier.heightIn(min = 48.dp).toggleable(similar, role = Role.Checkbox) { show ->
                        similar = show
                        if (!show && map.nodes.any { it.key == session.selected && it.onlySimilar }) session.selected = null
                    }, verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(similar, onCheckedChange = null)
                        Text("Show similar papers", Modifier.padding(start = 6.dp), style = MaterialTheme.typography.bodyMedium)
                    }
                }
                HorizontalDivider()
                MapContent(map, session, similar, list, timeline)
            }
        }
    }
}

internal fun MapNode.shortLabel(): String = with(hit.meta) { mapLabel(authors, mapYear(date), title) }

@Composable
private fun ColumnScope.MapContent(map: CitationMap, session: MapSession, similar: Boolean, list: Boolean, timeline: Boolean) {
    // Membership changes the fill, not the layout. Keep the viewport when adding a paper.
    val nodes = remember(map) {
        map.nodes.map { MapLayoutNode(it.key, it.seed, it.explored, mapYear(it.hit.meta.date), it.hit.citedBy, it.onlySimilar) }
    }
    val edges = remember(map.edges) { map.edges.map { MapLayoutEdge(it.from, it.to, it.link == MapLink.SIMILAR) } }
    val graph = remember(nodes, edges, similar) { CitationMapLayout(nodes, edges, similar) }
    val papers = remember(map, graph) {
        val byKey = map.nodes.associateBy { it.key }
        graph.nodes.map { byKey.getValue(it.key) }
    }
    val empty = when {
        map.nodes.size <= 1 -> "OpenAlex lists no connections for this paper."
        papers.size <= 1 -> "OpenAlex lists only similar papers for this one. Turn on Show similar papers to see them."
        else -> null
    }
    Box(Modifier.weight(1f).fillMaxWidth()) {
        when {
            list -> ConnectionList(graph, papers, session, empty)
            empty != null -> Text(empty, Modifier.align(Alignment.Center).padding(24.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
            else -> MapWithDetails(graph, papers, session, timeline)
        }
    }
    if (map.problems.isNotEmpty() || map.notes.isNotEmpty()) {
        HorizontalDivider()
        Column(Modifier.fillMaxWidth().heightIn(max = 88.dp).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 6.dp)) {
            map.problems.forEach { Warning(it) }
            map.notes.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
    }
}

@Composable
private fun MapWithDetails(graph: CitationMapLayout, papers: List<MapNode>, session: MapSession, timeline: Boolean) {
    val selected = papers.firstOrNull { it.key == session.selected }
    var drawing by remember(graph, timeline) { mutableStateOf<CitationMapLayout.Drawing?>(null) }
    LaunchedEffect(graph, timeline) {
        drawing = withContext(Dispatchers.Default) {
            if (timeline) graph.timeline() else CitationMapLayout.Drawing(graph.layout())
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val wide = maxWidth >= 600.dp
        Row(Modifier.fillMaxSize()) {
            Column(Modifier.weight(1f)) {
                val positions = drawing
                BoxWithConstraints(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    val cardHeight = if (!wide && selected != null) maxHeight * 0.48f else 0.dp
                    if (positions == null) CircularProgressIndicator()
                    else CitationCanvas(graph, positions, papers, session.selected, session.exploring, cardHeight) {
                        session.selected = it
                    }
                    if (!wide && selected != null) {
                        ElevatedCard(Modifier.align(Alignment.BottomCenter).fillMaxWidth().heightIn(max = cardHeight).padding(8.dp)) {
                            Details(selected, session)
                        }
                    }
                }
                MapLegend()
            }
            if (wide) {
                VerticalDivider()
                Box(Modifier.width(288.dp).fillMaxHeight()) {
                    if (selected == null) {
                        Text("Select a paper to see its details and explore its connections.", Modifier.padding(16.dp),
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    } else Details(selected, session)
                }
            }
        }
    }
}

@Composable
private fun Details(node: MapNode, session: MapSession) {
    key(node.key) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp)) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(vertical = 12.dp)) {
                PaperDetails(node, session, details = true)
            }
            IconButton({ session.selected = null }) { Icon(Icons.Filled.Close, "Close details") }
        }
    }
}

@Composable
private fun ConnectionList(graph: CitationMapLayout, papers: List<MapNode>, session: MapSession, empty: String?) {
    LazyColumn(Modifier.fillMaxSize().testTag("citation-map-list"), contentPadding = PaddingValues(horizontal = 16.dp)) {
        // An explored paper can lose its only link to another explored paper when Similar is off.
        val listed = mutableSetOf<Int>()
        for ((i, paper) in papers.withIndex()) {
            if (!paper.explored) continue
            if (listed.add(i)) {
                item(key = "heading:${paper.key}") { GroupTitle(if (paper.seed) "This paper" else "Explored paper") }
                item(key = "paper:${paper.key}") { PaperDetails(paper, session) }
            }
            val groups = graph.groups(i)
            for (relation in Relation.entries) {
                val rows = groups[relation] ?: continue
                listed.addAll(rows)
                val title = when (relation) {
                    Relation.Reference -> "References of"
                    Relation.Citing -> "Cited by"
                    Relation.Similar -> "Similar to"
                }
                val group = "$relation:${paper.key}"
                item(key = group) { GroupTitle("$title ${paper.shortLabel()}") }
                items(rows, key = { "$group/${papers[it].key}" }) { index ->
                    PaperDetails(papers[index], session)
                    HorizontalDivider()
                }
            }
        }
        if (empty != null) item { Text(empty, Modifier.padding(vertical = 12.dp)) }
    }
}

@Composable
private fun GroupTitle(title: String) {
    Text(title, Modifier.padding(top = 16.dp, bottom = 8.dp).semantics { heading() },
        style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PaperDetails(node: MapNode, session: MapSession, details: Boolean = false) {
    var expanded by remember(node.key) { mutableStateOf(false) }
    val hit = node.hit
    val meta = hit.meta
    val id = hit.inLibrary
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(meta.title.ifBlank { "Untitled" }, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
        if (meta.authors.isNotEmpty()) Text(meta.authors.take(12).joinToString(", ") + if (meta.authors.size > 12) " et al." else "",
            style = MaterialTheme.typography.bodyMedium, color = secondary)
        val cited = if (hit.citedBy == 1u) "Cited once" else "Cited ${hit.citedBy} times"
        Text(listOf(meta.journal, mapYear(meta.date)?.toString().orEmpty(), cited).filter { it.isNotBlank() }.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall, color = secondary)
        val membership = if (id == null) "Not in your library" else "In your library"
        val status = when {
            node.seed -> "Starting paper"
            node.explored -> "Explored"
            !node.explorable -> "Can't be looked up on OpenAlex"
            else -> null
        }
        Text(listOfNotNull(membership, status).joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = secondary)
        session.errors[node.key]?.let { Warning(it) }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (session.adding == node.key) {
                TextButton({}, enabled = false) { Text("Adding…") }
            } else if (id != null) {
                TextButton({ session.open(node) }) { Text("Open") }
            } else if (meta.doi.isNotBlank() || meta.pmid.isNotBlank()) {
                TextButton({ session.add(node) }, enabled = !session.busy) { Text("Add to Library") }
            }
            if (node.explorable && !node.explored) {
                OutlinedButton({ session.explore(node) }, enabled = !session.busy) {
                    Text(if (session.exploring == node.key) "Exploring…" else "Explore Connections")
                }
            }
            if (!details) {
                TextButton({ expanded = !expanded }) { Text(if (expanded) "Hide Abstract" else "Show Abstract") }
            }
        }
        if (details || expanded) {
            HorizontalDivider()
            when {
                !node.abstractChecked -> {
                    Text("Looking for the abstract…", color = secondary)
                    LaunchedEffect(node.key) { session.loadAbstract(node) }
                }
                meta.abstractText.isNotBlank() -> Text(meta.abstractText, style = MaterialTheme.typography.bodyMedium)
                else -> {
                    Text("No abstract available", color = secondary)
                    val page = if (meta.doi.isNotBlank()) "https://doi.org/" + Uri.encode(meta.doi.trim(), "/") else meta.url.trim()
                    val url = Uri.parse(page)
                    if (url.scheme?.lowercase() in listOf("https", "http") && !url.host.isNullOrEmpty()) {
                        val uri = LocalUriHandler.current
                        TextButton({ runCatching { uri.openUri(page) }.onFailure { session.errors[node.key] = "Couldn't open the paper page." } }) {
                            Text("Open Paper Page")
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Warning(message: String) {
    Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
}
