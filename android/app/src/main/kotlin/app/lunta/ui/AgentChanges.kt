package app.lunta.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.lunta.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.lunta_core.AgentChange
import uniffi.lunta_core.AgentChangeState
import uniffi.lunta_core.AgentRun
import uniffi.lunta_core.AgentUndoResult

/**
 * Agent changes: what AI agents (Claude, Codex… on a computer, through lunta-mcp) changed in the
 * library, from their own change logs, in runs, with Undo for one change or a run
 * (core/src/agent_changes.rs). Undo writes what was before as this device; what was changed
 * again since is left as it is, and said so. As on the Mac (apple/Shared/AgentChanges.swift).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentChangesScreen(model: AppModel) {
    var runs by remember { mutableStateOf<List<AgentRun>?>(null) }
    var working by remember { mutableStateOf<String?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val lib = model.library

    suspend fun load() { runs = withContext(Dispatchers.IO) { runCatching { lib?.agentChanges(100u) }.getOrNull() ?: emptyList() } }
    LaunchedEffect(model.papers) { if (working == null) load() }

    fun undo(key: String, work: () -> AgentUndoResult?) {
        working = key
        scope.launch {
            try {
                val r = withContext(Dispatchers.IO) { work() }
                if (r != null) {
                    val n = r.undone.size
                    message = (if (n == 0) "Nothing was undone." else "$n change${if (n == 1) "" else "s"} undone.") +
                        if (r.skipped.isEmpty()) "" else " Left as they are: " + r.skipped.joinToString("; ") { s ->
                            if (s.summary.isEmpty()) s.reason else "${s.summary} (${s.reason.replaceFirstChar { it.lowercase() }})"
                        } + "."
                    if (n > 0) model.reload()
                }
            } catch (e: Exception) {
                message = "Couldn't undo it: " + (e.message ?: e.toString())
            }
            working = null
            load()
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Agent changes", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton({ model.pop() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { pad ->
        val list = runs
        if (list == null) {
            Box(Modifier.padding(pad).fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            return@Scaffold
        }
        if (list.isEmpty()) {
            Box(Modifier.padding(pad).fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    "No agent has changed this library yet. Changes an agent makes (tags, folders, notes, details, papers added) are listed here, with Undo.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                )
            }
            return@Scaffold
        }
        LazyColumn(Modifier.padding(pad).fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
            message?.let { m -> item { Text(m, Modifier.padding(16.dp), style = MaterialTheme.typography.bodyMedium) } }
            for (run in list) {
                item(key = "run-" + run.id) {
                    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(runWhen(run), style = MaterialTheme.typography.titleSmall)
                            if (run.summary.isNotEmpty()) Text(run.summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        if (run.changes.size > 1) TextButton({ lib?.let { l -> undo(run.id) { l.undoAgentRun(run.id) } } }, enabled = run.canUndo && working == null) {
                            Text(if (working == run.id) "Undoing…" else "Undo all")
                        }
                    }
                }
                items(run.changes, key = { it.id }) { c ->
                    ChangeRow(c, working) { lib?.let { l -> undo(c.id) { l.undoAgentChanges(listOf(c.id)) } } }
                    HorizontalDivider(Modifier.padding(start = 16.dp), color = MaterialTheme.colorScheme.outlineVariant)
                }
            }
        }
    }
}

@Composable
private fun ChangeRow(c: AgentChange, working: String?, onUndo: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(c.summary, textDecoration = if (c.state == AgentChangeState.UNDONE) TextDecoration.LineThrough else null)
            val ba = when {
                c.before.isEmpty() && c.after.isEmpty() -> ""
                c.before.isEmpty() -> c.after
                c.after.isEmpty() -> "Was: ${c.before}"
                '\n' in c.before || '\n' in c.after -> "Before: ${c.before}\nAfter: ${c.after}"
                else -> "${c.before} → ${c.after}"
            }
            if (ba.isNotEmpty()) Text(ba, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 8, overflow = TextOverflow.Ellipsis)
        }
        when (c.state) {
            AgentChangeState.CAN_UNDO -> TextButton(onUndo, enabled = working == null) { Text(if (working == c.id) "Undoing…" else "Undo") }
            AgentChangeState.UNDONE -> Text("Undone", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            AgentChangeState.CHANGED_SINCE -> Text("Changed since", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            AgentChangeState.CANT_UNDO -> Text("Can't be undone", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

private fun runWhen(r: AgentRun): String {
    val zone = java.time.ZoneId.systemDefault()
    val start = java.time.Instant.ofEpochMilli(r.start).atZone(zone)
    val end = java.time.Instant.ofEpochMilli(r.end).atZone(zone)
    val fmt = java.time.format.DateTimeFormatter.ofLocalizedDateTime(java.time.format.FormatStyle.MEDIUM, java.time.format.FormatStyle.SHORT)
    val time = java.time.format.DateTimeFormatter.ofLocalizedTime(java.time.format.FormatStyle.SHORT)
    return start.format(fmt) + if (r.end - r.start >= 60_000 && start.toLocalDate() == end.toLocalDate()) " – " + end.format(time) else ""
}
